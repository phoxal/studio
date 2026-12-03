//! Shared capability previews and compact collections for Solid and Joint rows.
use super::*;

pub(super) fn preview(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    id: &ObjectId,
    name: &str,
    capabilities: &[Capability],
    draw: impl FnOnce(&mut egui::Ui) -> widgets::tree::RowResponse,
) -> widgets::tree::RowResponse {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 2.;
        ui.horizontal(|ui| {
            let mut types: Vec<Vec<&Capability>> = Vec::new();
            for capability in capabilities {
                if let Some(group) = types
                    .iter_mut()
                    .find(|group| group[0].kind == capability.kind)
                {
                    group.push(capability);
                } else {
                    types.push(vec![capability]);
                }
            }
            let slots = (((ui.available_width() - 110.) / 24.).floor().max(0.) as usize)
                .min(3)
                .min(types.len());
            let hidden = types.iter().skip(slots).map(Vec::len).sum::<usize>();
            let width =
                (ui.available_width() - slots as f32 * 24. - if hidden > 0 { 32. } else { 0. })
                    .max(44.);
            let response = ui
                .allocate_ui_with_layout(
                    egui::vec2(width, 32.),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(width);
                        draw(ui)
                    },
                )
                .inner;
            for group in types.iter().take(slots) {
                let first = group[0];
                let label = if group.len() == 1 {
                    if first.name == first.kind {
                        format!("{} on {name}", first.kind)
                    } else {
                        format!("{} · {}", first.name, first.kind)
                    }
                } else {
                    format!(
                        "{} {} on {name}",
                        group.len(),
                        ui::object_summary::plural(first.kind)
                    )
                };
                if widgets::tree::feature_icon(
                    ui,
                    first.icon,
                    &label,
                    group
                        .iter()
                        .any(|cap| cap.section.is_none() && editor.selected() == Some(&cap.id)),
                )
                .clicked()
                {
                    if group.len() == 1 {
                        open_capability(ui.ctx(), editor, first);
                    } else {
                        reveal_capabilities(ui.ctx(), editor, id);
                    }
                }
            }
            if hidden > 0 {
                let more = ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(format!("+{hidden}"))
                                .small()
                                .color(theme::SECONDARY.color()),
                        )
                        .frame(false),
                    )
                    .on_hover_text(format!(
                        "Show all {} capabilities on {name}",
                        capabilities.len()
                    ));
                more.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        true,
                        format!("More capabilities on {name}"),
                    )
                });
                if more.clicked() {
                    reveal_capabilities(ui.ctx(), editor, id);
                }
            }
            response
        })
        .inner
    })
    .inner
}

#[derive(Clone)]
pub(super) struct Capability {
    pub(super) id: ObjectId,
    pub(super) name: String,
    pub(super) kind: &'static str,
    pub(super) icon: Icon,
    pub(super) section: Option<&'static str>,
}
fn reveal_capabilities(ctx: &egui::Context, editor: &Editor, owner: &ObjectId) {
    ctx.data_mut(|d| {
        d.insert_temp(
            egui::Id::new(("object-children-reveal", &editor.active, owner)),
            true,
        )
    });
}
fn open_capability(ctx: &egui::Context, editor: &mut Editor, capability: &Capability) {
    if let Some(section) = capability.section {
        ctx.data_mut(|d| d.insert_temp(egui::Id::new(section).with("reveal"), true));
    }
    super::super::relationships::navigate(editor, capability.id.clone());
}
/// A collection holds full readable names, with subgroups only for repeated types.
pub(super) fn capability_rows(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    owner: &ObjectId,
    capabilities: &[Capability],
) {
    let mut types: Vec<Vec<&Capability>> = Vec::new();
    for capability in capabilities {
        if let Some(group) = types.iter_mut().find(|g| g[0].kind == capability.kind) {
            group.push(capability);
        } else {
            types.push(vec![capability]);
        }
    }
    for group in types {
        let kind = group[0].kind;
        let rows = |ui: &mut egui::Ui, editor: &mut Editor| {
            for cap in &group {
                if cap.section.is_some() {
                    if (widgets::tree::TreeRow {
                        label: &cap.name,
                        icon: cap.icon,
                        icon_color: theme::SECONDARY.color(),
                        selected: false,
                        muted: false,
                    })
                    .show(ui)
                    .on_hover_text(format!(
                        "{} on {}",
                        cap.kind,
                        editor
                            .document()
                            .map_or_else(|| owner.to_string(), |doc| doc.object_name(owner))
                    ))
                    .clicked()
                    {
                        open_capability(ui.ctx(), editor, cap);
                    }
                } else {
                    let response = object_row_named(ui, editor, &cap.id, cap.icon, "", &cap.name);
                    let response = if cap.name != kind {
                        response.on_hover_text(kind)
                    } else {
                        response
                    };
                    ui.ctx()
                        .accesskit_node_builder(response.id, |n| n.set_description(kind));
                }
            }
        };
        if group.len() == 1 {
            rows(ui, editor);
            continue;
        }
        let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(
            ui.ctx(),
            ui.make_persistent_id(("capability-type", &editor.active, owner, kind)),
            false,
        );
        let reveal = super::super::structure::reveal(ui, editor)
            .or_else(|| super::super::object_editor::renaming(editor).cloned());
        if reveal
            .as_ref()
            .is_some_and(|id| group.iter().any(|cap| &cap.id == id))
        {
            state.set_open(true);
        }
        let title = ui::object_summary::plural(kind);
        let label = format!("Toggle {title} on {owner}");
        let header = widgets::tree::branch_header(ui, &mut state, &label, |ui, _| {
            widgets::tree::group_label(ui, title, group[0].icon, group.len())
        });
        if header.inner.clicked() {
            state.toggle(ui);
        }
        let body = state.show_body_indented(&header.response, ui, |ui| rows(ui, editor));
        widgets::tree::remember_branch(
            ui,
            title,
            group[0].icon,
            &header.response,
            body.map(|b| b.response.rect),
        );
    }
}
pub(super) fn joint_row(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    doc: &crate::source::SourceDocument,
    joint: &crate::source::Joint,
) {
    let mut capabilities = Vec::new();
    for (present, kind, icon, section) in [
        (
            joint.actuation.is_some(),
            "Actuation",
            Icon::Actuation,
            "joint-actuation",
        ),
        (
            joint.encoder.is_some(),
            "Encoder",
            Icon::Encoder,
            "joint-encoder",
        ),
        (joint.brake.is_some(), "Brake", Icon::Brake, "joint-brake"),
    ] {
        if present {
            capabilities.push(Capability {
                id: joint.id.clone(),
                name: kind.into(),
                kind,
                icon,
                section: Some(section),
            });
        }
    }
    let kind = match joint.kind {
        crate::source::JointKind::Fixed => "Fixed",
        crate::source::JointKind::Rotational => "Rotational",
        crate::source::JointKind::Linear => "Linear",
    };
    let help = format!(
        "{kind} · {} ↔ {}",
        doc.object_name(&joint.a),
        doc.object_name(&joint.b)
    );
    if capabilities.is_empty() {
        let response = object_row_named(
            ui,
            editor,
            &joint.id,
            Icon::joint(joint.kind),
            "",
            &doc.object_name(&joint.id),
        )
        .on_hover_text(&help);
        ui.ctx()
            .accesskit_node_builder(response.id, |n| n.set_description(help.as_str()));
    } else {
        object_branch(
            ui,
            editor,
            &joint.id,
            Icon::joint(joint.kind),
            &capabilities,
            |ui, editor| capability_rows(ui, editor, &joint.id, &capabilities),
        );
    }
}
