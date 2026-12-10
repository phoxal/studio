//! Edit the local typed software routes of the active System.
use crate::{
    app::Editor,
    linux_setup::Stage,
    powered::build::{
        LinuxReadiness,
        composition::{ContractSource, PairDecision, PairMismatch},
        managed_check_readiness,
    },
    software_check::{self, compatibility, semantic},
    source::{Connection, Edit, PortReference, RelativeOccurrencePath},
    ui::{icons::Icon, theme, widgets},
};
use bevy_egui::egui;
use phoxal::{
    model::identity::{ObjectId, SourceDigest},
    port::Direction,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Clone)]
pub(in crate::workbench) struct Draft {
    revision: SourceDigest,
    id: ObjectId,
    original: Option<Connection>,
    from: String,
    to: String,
    focus: bool,
    seeded: bool,
    check_on_open: bool,
    review_on_open: bool,
    reviewing_existing: bool,
    error: Option<String>,
}

impl Draft {
    pub(in crate::workbench) fn new(revision: SourceDigest, original: Option<&Connection>) -> Self {
        Self {
            revision,
            id: original.map_or_else(
                || crate::construction::id("connection"),
                |connection| connection.id.clone(),
            ),
            original: original.cloned(),
            from: original.map_or_else(String::new, |connection| connection.from.to_string()),
            to: original.map_or_else(String::new, |connection| connection.to.to_string()),
            focus: true,
            seeded: false,
            check_on_open: false,
            review_on_open: false,
            reviewing_existing: false,
            error: None,
        }
    }

    pub(in crate::workbench) fn revision(&self) -> SourceDigest {
        self.revision
    }

    pub(in crate::workbench) fn is_add(&self) -> bool {
        self.original.is_none()
    }

    pub(in crate::workbench) fn seed(
        &mut self,
        output: &PortReference,
        input: Option<&PortReference>,
    ) {
        self.from = output.to_string();
        self.to = input.map(ToString::to_string).unwrap_or_default();
        self.focus = false;
        self.seeded = true;
        self.check_on_open = true;
    }

    pub(in crate::workbench) fn review_current(mut self) -> Self {
        self.review_on_open = true;
        self.reviewing_existing = true;
        self
    }

    pub(in crate::workbench) fn title(&self) -> &'static str {
        if self.is_add() {
            "Add Connection"
        } else if self.reviewing_existing {
            "Review Confirmation"
        } else {
            "Replace endpoint"
        }
    }

    fn connection(&self) -> Option<Connection> {
        Some(Connection {
            id: self.id.clone(),
            from: PortReference::parse(self.from.trim())?,
            to: PortReference::parse(self.to.trim())?,
            confirmation: None,
        })
    }

    fn needs_fan_out(&self, connections: &[Connection], output: &PortReference) -> bool {
        connections
            .iter()
            .any(|connection| &connection.from == output && connection.id != self.id)
    }

    fn apply(
        &self,
        editor: &mut Editor,
        source: &Path,
        connections: &[Connection],
        approval: Approval,
    ) -> Result<(), String> {
        if editor
            .document()
            .is_none_or(|document| document.digest() != self.revision)
        {
            return Err("The System changed. Reopen the connection before applying.".into());
        }
        let mut connection = self
            .connection()
            .ok_or("Choose both connection endpoints.")?;
        let review = match approval {
            Approval::Nominal => compatibility::reviewed_inputs(
                editor,
                &connection.from,
                &connection.to,
                self.needs_fan_out(connections, &connection.from),
            )?,
            Approval::Reviewed { confirm } => {
                let admission = semantic::admit(editor, &connection, confirm)?;
                connection.confirmation = admission.confirmation;
                admission.files
            }
        };
        if self.original.as_ref() == Some(&connection) {
            return Ok(());
        }
        let mut changed = false;
        let applied = editor.apply_to_checked(source, &[Edit::SetConnection(connection)], |_| {
            review.verify_current().map_err(|_| {
                changed = true;
                "Rust inputs changed or could not be read. Review the current connection again."
                    .into()
            })
        });
        if changed {
            compatibility::cancel(editor);
            semantic::cancel(editor);
        }
        if let Some(warning) = applied? {
            editor.fail(warning);
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Approval {
    Nominal,
    Reviewed { confirm: bool },
}

enum PairReview {
    Pending,
    Requested,
    Ready { confirm: bool, current: bool },
}

impl Approval {
    fn action(self, add: bool) -> &'static str {
        match (self, add) {
            (Self::Reviewed { confirm: true }, true) => "Confirm and Connect",
            (Self::Reviewed { confirm: true }, false) => "Confirm Connection",
            (_, true) => "Connect",
            (_, false) => "Apply",
        }
    }
}

pub(in crate::workbench) fn edit_row(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    source: &Path,
    connections: &[Connection],
    mut draft: Draft,
    editable: bool,
) -> Option<Draft> {
    let ports = PortChoices::for_system(editor, connections, draft.original.as_ref());
    let discover = editable && software_check::displayed_inventory(editor).is_none();
    let primary = widgets::button::action_size(ui, "Confirm and Connect");
    let close = widgets::button::action_size(ui, "Close Draft");
    let spacing = ui.spacing().item_spacing;
    let footer_height = if primary.x + spacing.x + close.x > ui.available_width() {
        primary.y + close.y + spacing.y
    } else {
        primary.y.max(close.y)
    };
    let body_height = (ui.available_height() - footer_height - spacing.y - theme::GAP).max(0.);
    let scroll_id = ui.make_persistent_id(("connection-draft", &draft.id));
    let body = |ui: &mut egui::Ui| {
        if discover {
            software_check::validate_action_named(ui, editor, "Discover ports");
        }
        let seeded = draft.seeded;
        if seeded {
            ui.weak("Output");
            ui.label(&draft.from);
            if !draft.to.is_empty() {
                ui.weak("Input");
                if let Some(input) = PortReference::parse(draft.to.trim()) {
                    ui.label(endpoint_label(editor, &input))
                        .on_hover_text(&draft.to);
                } else {
                    ui.label(&draft.to);
                }
            }
        }
        let mut fields = |ui: &mut egui::Ui| {
            ui.add_enabled_ui(editable, |ui| {
                let from = endpoint_field(
                    ui,
                    editor,
                    Direction::Output,
                    &mut draft.from,
                    &ports.outputs,
                    draft.focus && editable,
                );
                let to = endpoint_field(
                    ui,
                    editor,
                    Direction::Input,
                    &mut draft.to,
                    &ports.inputs,
                    false,
                );
                draft.focus = false;
                if from || to {
                    draft.error = None;
                    draft.review_on_open = false;
                    draft.reviewing_existing = false;
                    semantic::cancel(editor);
                }
                if from {
                    draft.check_on_open = PortReference::parse(draft.from.trim())
                        .is_some_and(|port| ports.outputs.0.contains_key(&port));
                }
            });
        };
        if seeded {
            egui::CollapsingHeader::new("Edit endpoints")
                .id_salt(scroll_id)
                .show(ui, fields);
        } else {
            fields(ui);
        }
        let mut action = (Approval::Nominal, false);
        let mut checking = false;
        if editable {
            let typed_input = PortReference::parse(draft.to.trim());
            let occupied = typed_input.as_ref().is_some_and(|input| {
                connections
                    .iter()
                    .any(|link| &link.to == input && link.id != draft.id)
            });
            if occupied {
                ui.colored_label(theme::WARNING.color(), "This input already has a producer.");
            }
            let pair = draft.connection();
            let review = pair
                .as_ref()
                .and_then(|pair| semantic::status(editor, pair));
            let query = if review.is_none() && !draft.review_on_open {
                PortReference::parse(draft.from.trim()).map(|output| {
                    let needs_fan_out = draft.needs_fan_out(connections, &output);
                    let mut candidates = ports.inputs.references();
                    if !occupied
                        && let Some(input) = &typed_input
                        && !candidates.contains(input)
                    {
                        candidates.push(input.clone());
                    }
                    compatibility::Query {
                        output,
                        candidates,
                        needs_fan_out,
                    }
                })
            } else {
                None
            };
            let nominal = query
                .as_ref()
                .and_then(|query| compatibility::status(editor, query));
            let nominal_match = match &nominal {
                Some(
                    compatibility::Status::Compatible(ports)
                    | compatibility::Status::Rechecking(ports),
                ) => typed_input
                    .as_ref()
                    .is_some_and(|input| ports.contains(input)),
                _ => false,
            };
            let finding = matches!(nominal, Some(compatibility::Status::Checking(_)));
            checking = matches!(review, Some(semantic::Status::Checking(_))) || finding;
            let can_review = !finding && !nominal_match && !occupied && pair.is_some();
            let can_find = query
                .as_ref()
                .is_some_and(|query| !query.candidates.is_empty());
            let can_start =
                !software_check::building(editor) && !software_check::build_pending(editor);
            if can_review || can_find {
                ui.add_space(theme::GAP / 2.);
            }
            if !checking && (can_review || can_find) && can_start {
                let readiness = managed_check_readiness();
                if matches!(readiness, Ok(LinuxReadiness::Setup(_))) {
                    ui.weak("First check · 617 MB download");
                }
                if !matches!(readiness, Ok(LinuxReadiness::Ready)) {
                    draft.check_on_open = false;
                    draft.review_on_open = false;
                }
            }
            let mut requested = false;
            if can_review && let Some(pair) = pair {
                // Keep the selected-pair action above the changing candidate results.
                let id = ui.make_persistent_id(("selected-pair-review", &pair.id));
                match ui
                    .scope_builder(egui::UiBuilder::new().id(id), |ui| {
                        review_pair(
                            ui,
                            editor,
                            pair,
                            review,
                            &mut draft.review_on_open,
                            can_start,
                        )
                    })
                    .inner
                {
                    Ok(PairReview::Pending) => {}
                    Ok(PairReview::Requested) => {
                        requested = true;
                        draft.check_on_open = false;
                        draft.error = None;
                    }
                    Ok(PairReview::Ready { confirm, current }) => {
                        action = (Approval::Reviewed { confirm }, current);
                        if current {
                            draft.error = None;
                        }
                    }
                    Err(error) => draft.error = Some(error),
                }
            }
            if let Some(query) = query.filter(|_| !requested) {
                let previous_input = draft.to.clone();
                match compatible_inputs(
                    ui,
                    editor,
                    query,
                    nominal,
                    &mut draft.to,
                    &mut draft.check_on_open,
                    can_start,
                ) {
                    Ok(verified) => {
                        action.1 = verified && !occupied;
                        if verified || draft.to != previous_input {
                            draft.error = None;
                        }
                    }
                    Err(error) => draft.error = Some(error),
                }
            }
            if PortReference::parse(draft.from.trim()).is_none() {
                compatibility::cancel(editor);
            }
        }
        if let Some(error) = &draft.error {
            ui.colored_label(theme::ERROR.color(), error);
        }
        (action, checking)
    };
    let (action, checking) = egui::ScrollArea::vertical()
        .id_salt(scroll_id)
        .max_height(body_height)
        .show(ui, |ui| ui.group(body).inner)
        .inner;
    ui.add_space(theme::GAP / 2.);
    ui.horizontal_wrapped(|ui| {
        let apply = widgets::button::action(
            ui,
            action.0.action(draft.is_add()),
            widgets::Action::Primary,
            editable && action.1,
        );
        let close = if checking { "Close Draft" } else { "Cancel" };
        if widgets::button::action(ui, close, widgets::Action::Ordinary, true).clicked() {
            return None;
        }
        if apply.clicked() {
            match draft.apply(editor, source, connections, action.0) {
                Ok(()) => {
                    editor.select(draft.id.clone());
                    return None;
                }
                Err(error) => draft.error = Some(error),
            }
        }
        Some(draft)
    })
    .inner
}

fn review_pair(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    pair: Connection,
    status: Option<semantic::Status>,
    start_on_open: &mut bool,
    can_check: bool,
) -> Result<PairReview, String> {
    if let Some(semantic::Status::Checking(stage)) = status {
        if check_progress(ui, stage, "Reviewing Rust contracts…", "Cancel review") {
            semantic::cancel(editor);
        }
        return Ok(PairReview::Pending);
    }
    if widgets::button::action(
        ui,
        if status.is_some() {
            "Review Again"
        } else {
            "Review Selected Input"
        },
        widgets::Action::Ordinary,
        can_check,
    )
    .clicked()
        || (*start_on_open && can_check)
    {
        *start_on_open = false;
        semantic::start(editor, pair)?;
        return Ok(PairReview::Requested);
    }
    match status {
        Some(semantic::Status::Reviewed {
            decision: PairDecision::Nominal,
            current,
            ..
        }) => {
            ui.label("Both ports use the same Rust payload type.");
            if !current {
                ui.weak("Rechecking Rust inputs…");
            }
            Ok(PairReview::Ready {
                confirm: false,
                current,
            })
        }
        Some(semantic::Status::Reviewed {
            decision: PairDecision::Structural { .. },
            details: Some(details),
            current,
        }) => {
            ui.group(|ui| {
                ui.strong("Matching wire schemas");
                review_endpoint(ui, editor, "Output", &details.output)?;
                review_endpoint(ui, editor, "Input", &details.input)?;
                ui.weak("Shared wire schema");
                ui.add(egui::Label::new(egui::RichText::new(&details.wire_schema).monospace()).wrap());
                ui.label("Before connecting, check that both payloads use the same meaning, units, reference frame and valid values.");
                if !current {
                    ui.weak("Rechecking Rust inputs…");
                }
                Ok::<_, String>(())
            }).inner?;
            Ok(PairReview::Ready {
                confirm: true,
                current,
            })
        }
        Some(semantic::Status::Reviewed {
            decision: PairDecision::Incompatible { reason },
            ..
        }) => {
            let detail = match reason {
                PairMismatch::Protocol => "These ports use different directions or protocols.",
                PairMismatch::WireSchema => {
                    "These payloads have different wire schemas. Use a Behavior to transform the payload."
                }
            };
            ui.colored_label(theme::WARNING.color(), detail);
            Ok(PairReview::Pending)
        }
        Some(semantic::Status::Failed(error)) => {
            widgets::diagnostics::disclosure(ui, "Connection review unavailable", &error);
            Ok(PairReview::Pending)
        }
        _ => Ok(PairReview::Pending),
    }
}

fn review_endpoint(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    label: &str,
    code: &ContractSource,
) -> Result<(), String> {
    ui.weak(label);
    let package = code.manifest.parent().unwrap_or(&code.manifest);
    let package_name = package
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("Rust package");
    ui.add(egui::Label::new(code.payload.as_deref().unwrap_or(package_name)).wrap());
    if widgets::button::action(
        ui,
        &format!("Open {label} Code"),
        widgets::Action::Ordinary,
        true,
    )
    .on_hover_text(code.manifest.display().to_string())
    .clicked()
    {
        crate::code_editor::open(editor, &code.owner, &code.manifest)?;
    }
    Ok(())
}

fn compatible_inputs(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    query: compatibility::Query,
    status: Option<compatibility::Status>,
    input: &mut String,
    start_check: &mut bool,
    can_check: bool,
) -> Result<bool, String> {
    if status.is_some() {
        *start_check = false;
    }
    if let Some(compatibility::Status::Checking(stage)) = status {
        if check_progress(ui, stage, "Checking compatible inputs…", "Cancel check") {
            compatibility::cancel(editor);
        }
        return Ok(false);
    }
    let can_check = can_check && !query.candidates.is_empty();
    let verified = matches!(
        status,
        Some(compatibility::Status::Compatible(_) | compatibility::Status::Rechecking(_))
    );
    if !verified
        && widgets::button::action(
            ui,
            "Find Compatible Inputs",
            widgets::Action::Ordinary,
            can_check,
        )
        .on_hover_text(
            "Check the available input types against this output with the Rust compiler.",
        )
        .clicked()
        || *start_check && can_check
    {
        *start_check = false;
        compatibility::start(editor, query)?;
        return Ok(false);
    }
    let rechecking = matches!(&status, Some(compatibility::Status::Rechecking(_)));
    match status {
        Some(
            compatibility::Status::Compatible(ports) | compatibility::Status::Rechecking(ports),
        ) if ports.is_empty() => {
            ui.weak("No available inputs passed the Rust check.");
            if rechecking {
                ui.weak("Rechecking Rust inputs…");
            }
        }
        Some(
            compatibility::Status::Compatible(ports) | compatibility::Status::Rechecking(ports),
        ) => {
            if !rechecking && input.trim().is_empty() {
                let mut external = ports.iter().filter(|port| port.owner != query.output.owner);
                let preferred = match (external.next(), external.next()) {
                    (Some(only), None) => Some(only),
                    _ if ports.len() == 1 => ports.first(),
                    _ => None,
                };
                if let Some(port) = preferred {
                    *input = port.to_string();
                }
            }
            if ports.len() > 1 || !ports.iter().any(|port| port.to_string() == input.trim()) {
                let picker = ui.make_persistent_id("compatible-input-search");
                let selected = PortReference::parse(input.trim());
                let selected_label = selected
                    .as_ref()
                    .filter(|input| ports.contains(input))
                    .map_or_else(
                        || "Choose a verified input".into(),
                        |port| endpoint_label(editor, port),
                    );
                widgets::form::stacked_choice(
                    ui,
                    "checked-compatible-inputs",
                    "Compatible inputs",
                    &selected_label,
                    |ui| {
                        let mut search = ui
                            .data(|data| data.get_temp::<String>(picker))
                            .unwrap_or_default();
                        widgets::text_field::search(
                            ui,
                            &mut search,
                            "Find an input",
                            "Search compatible inputs",
                        );
                        ui.data_mut(|data| data.insert_temp(picker, search.clone()));
                        let search = search.trim().to_lowercase();
                        for port in &ports {
                            let path = port.to_string();
                            let label = endpoint_label(editor, port);
                            if !label.to_lowercase().contains(&search)
                                && !path.to_lowercase().contains(&search)
                            {
                                continue;
                            }
                            if ui
                                .selectable_label(input == &path, &label)
                                .on_hover_text(&path)
                                .clicked()
                            {
                                *input = path;
                                ui.close();
                            }
                        }
                    },
                );
            }
            let verified =
                PortReference::parse(input.trim()).is_some_and(|input| ports.contains(&input));
            if rechecking {
                ui.weak("Rechecking Rust inputs…");
            } else if !input.trim().is_empty() {
                if verified {
                    ui.colored_label(theme::SUCCESS.color(), "Compatible");
                } else {
                    ui.colored_label(
                        theme::WARNING.color(),
                        "Choose a verified input or check the selected input again.",
                    );
                }
            }
            return Ok(verified && !rechecking);
        }
        Some(compatibility::Status::Failed(error)) => {
            widgets::diagnostics::disclosure(ui, "Compatibility check unavailable", &error);
        }
        _ if query.candidates.is_empty() => {
            ui.weak("Validate to list available inputs, or enter an input by name.");
        }
        _ => {}
    }
    Ok(false)
}

fn check_progress(ui: &mut egui::Ui, stage: Option<Stage>, activity: &str, cancel: &str) -> bool {
    ui.horizontal(|ui| {
        ui.spinner();
        match stage {
            Some(stage) => {
                ui.add(egui::Label::new(stage.compact_label()).wrap())
                    .on_hover_text(stage.label());
            }
            None => {
                ui.add(egui::Label::new(activity).wrap());
            }
        }
    });
    widgets::button::action(ui, cancel, widgets::Action::Ordinary, true).clicked()
}

pub(in crate::workbench) fn driver_occurrence_name<'a>(
    editor: &'a Editor,
    owner: &RelativeOccurrencePath,
) -> Option<&'a str> {
    let graph = editor.graph.as_ref()?;
    let scope = editor
        .occurrence
        .iter()
        .chain(owner.instances())
        .cloned()
        .collect::<Vec<_>>();
    graph.assembly(&scope)?.integration.driver.as_ref()?;
    graph.named_scope(&scope)
}

pub(in crate::workbench) fn endpoint_label(editor: &Editor, reference: &PortReference) -> String {
    driver_occurrence_name(editor, &reference.owner).map_or_else(
        || reference.to_string(),
        |name| format!("{name} · {}", reference.port),
    )
}

fn endpoint_field(
    ui: &mut egui::Ui,
    editor: &Editor,
    direction: Direction,
    value: &mut String,
    ports: &EndpointChoices,
    focus: bool,
) -> bool {
    let (label, picker, help) = match direction {
        Direction::Output => (
            "Output",
            "Choose an output",
            "Choose a public Rust output from the current software check.",
        ),
        Direction::Input => (
            "Input",
            "Choose an available input",
            "Choose an unassigned public Rust input from the current software check.",
        ),
    };
    let label = ui.label(label);
    if let Some(reference) = PortReference::parse(value.trim())
        && let Some(name) = driver_occurrence_name(editor, &reference.owner)
    {
        ui.weak(format!("{name} · {}", reference.port));
    }
    ui.horizontal(|ui| {
        let choose_width = if ports.is_empty() {
            0.
        } else {
            30. + ui.spacing().item_spacing.x
        };
        let response = ui
            .add_sized(
                [
                    (ui.available_width() - choose_width).max(20.),
                    theme::CONTROL_HEIGHT,
                ],
                widgets::text_field::singleline(value)
                    .configure(|field| field.hint_text("owner.port")),
            )
            .labelled_by(label.id);
        if focus {
            response.request_focus();
        }
        let mut changed = response.changed();
        if !ports.is_empty() {
            widgets::button::toolbar_menu(ui, Icon::Select, picker, help, true, |ui| {
                for (reference, detail) in &ports.0 {
                    let port = reference.to_string();
                    if ui
                        .selectable_label(*value == port, endpoint_label(editor, reference))
                        .on_hover_text(format!("{port}\n{detail}"))
                        .clicked()
                    {
                        *value = port;
                        changed = true;
                        ui.close();
                    }
                }
            });
        }
        changed
    })
    .inner
}

#[derive(Default)]
struct EndpointChoices(BTreeMap<PortReference, String>);

impl EndpointChoices {
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn references(&self) -> Vec<PortReference> {
        self.0.keys().cloned().collect()
    }
}

#[derive(Default)]
struct PortChoices {
    outputs: EndpointChoices,
    inputs: EndpointChoices,
}

impl PortChoices {
    fn for_system(
        editor: &mut Editor,
        connections: &[Connection],
        original: Option<&Connection>,
    ) -> Self {
        let mut ports = Self::default();
        let occupied = connections
            .iter()
            .filter(|connection| original.is_none_or(|original| connection.id != original.id))
            .map(|connection| &connection.to)
            .collect::<BTreeSet<_>>();
        for port in crate::software_check::displayed_ports(editor)
            .iter()
            .filter(|port| port.public && port.simulation)
        {
            let choices = match port.direction {
                Direction::Output => &mut ports.outputs,
                Direction::Input if !occupied.contains(&port.reference) => &mut ports.inputs,
                Direction::Input => continue,
            };
            choices.0.insert(
                port.reference.clone(),
                format!("{} · {}", port.kind, port.payload.label()),
            );
        }
        ports
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_actions_fit_below_scrollable_review_details() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("system.xml");
        std::fs::write(
            &source,
            r#"<system schema="1" uid="uid://5xznrh2synb5jnc4vguhojdpha"/>"#,
        )
        .unwrap();
        let session = crate::documents::DocumentSession::open(&source).unwrap();
        let mut editor = Editor::testing(session);
        let mut draft = Draft::new(editor.document().unwrap().digest(), None);
        draft.error = Some("A long connection diagnostic requires scrolling. ".repeat(24));
        let ctx = crate::ui_qualification::context();
        ctx.enable_accesskit();
        let panel = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(210., 320.));
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(panel),
                ..Default::default()
            },
            |ui| {
                edit_row(ui, &mut editor, &source, &[], draft.clone(), true);
            },
        );
        let nodes = output.platform_output.accesskit_update.as_ref().unwrap();
        for action in ["Connect", "Cancel"] {
            let bounds = nodes
                .nodes
                .iter()
                .find_map(|(_, node)| {
                    (node.label() == Some(action))
                        .then(|| node.bounds())
                        .flatten()
                })
                .expect(action);
            assert!(
                bounds.y1 <= f64::from(panel.bottom()),
                "{action} is clipped at {bounds:?}"
            );
            assert!(
                bounds.x1 <= f64::from(panel.right()),
                "{action} is clipped at {bounds:?}"
            );
        }
        output.drop_without_applying_deltas();
    }
}
