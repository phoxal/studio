//! Relationship links navigate existing identities and preserve pending editor drafts.
use super::*;
use crate::source::{AttachmentMethod, Endpoint, SourceDocument};
pub fn target(endpoint: &Endpoint) -> ObjectId {
    match endpoint {
        Endpoint::Solid(id) => id.clone(),
        Endpoint::Body { solid, .. } if endpoint.child().is_none() => solid.clone(),
        endpoint => ObjectId::new(endpoint.child().unwrap().as_str()).unwrap(),
    }
}
pub fn label(
    doc: &SourceDocument,
    root: Option<&crate::resolution::ResolvedRoot>,
    scope: &[phoxal::model::identity::InstanceId],
    endpoint: &Endpoint,
) -> String {
    let mut name = doc.object_name(&target(endpoint));
    let (path, object) = match endpoint {
        Endpoint::Solid(_) => return name,
        Endpoint::Body { path, solid } => (path.as_slice(), solid),
        Endpoint::Mount { child, mount } => (std::slice::from_ref(child), mount),
    };
    let occurrence = |depth: usize| {
        root?.occurrences.iter().find(|occurrence| {
            occurrence.path.instances.strip_prefix(scope) == Some(&path[..depth])
        })
    };
    for (index, child) in path.iter().enumerate().skip(1) {
        name.push_str(" / ");
        name.push_str(
            occurrence(index + 1)
                .and_then(|o| o.label.as_deref())
                .unwrap_or(child.as_str()),
        );
    }
    let object_name = occurrence(path.len()).and_then(|o| {
        Some(
            root?
                .definitions
                .get(&o.source)?
                .document
                .object_name(object),
        )
    });
    format!(
        "{name} / {}",
        object_name.as_deref().unwrap_or(object.as_str())
    )
}
pub fn navigate(editor: &mut Editor, id: ObjectId) {
    super::object_editor::relationship(editor, id);
}
pub fn object(ui: &mut egui::Ui, editor: &mut Editor, prefix: &str, id: &ObjectId) {
    let Some(doc) = editor.document() else { return };
    let name = doc.object_name(id);
    let enabled = doc.object_element(id.as_str()).is_some();
    if ui.add_enabled_ui(enabled, |ui| widgets::button::status_link(ui, &format!("{prefix} {name}"), theme::ACCENT.color(), "Open this object's properties. Unapplied edits remain pinned until Apply or Cancel.")).inner.clicked() {
        navigate(editor, id.clone());
    }
}
pub fn endpoints(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    a: (&str, &Endpoint),
    b: (&str, &Endpoint),
) {
    ui.horizontal_wrapped(|ui| {
        endpoint(ui, editor, a.0, a.1);
        ui.weak("↔");
        endpoint(ui, editor, b.0, b.1);
    });
}
pub fn related(ui: &mut egui::Ui, editor: &mut Editor, owner: &ObjectId) {
    let Some(doc) = editor.document() else { return };
    let mut links = Vec::new();
    let mut parents = Vec::new();
    if let Definition::Assembly(component) = doc.definition() {
        links.extend(
            component
                .joints
                .iter()
                .filter(|joint| &joint.a == owner || &joint.b == owner)
                .map(|joint| (joint.id.clone(), "Joint")),
        );
    }
    if let Some(integration) = doc.definition().integration() {
        links.extend(
            integration
                .attachments
                .iter()
                .filter(|a| target(&a.a) == *owner || target(&a.b) == *owner)
                .map(|a| (a.id.clone(), "Attachment")),
        );
        parents.extend(
            integration
                .attachments
                .iter()
                .filter(|a| target(&a.b) == *owner && target(&a.a) != *owner)
                .map(|a| (a.a.clone(), a.method)),
        );
    }
    let primary_group = (!parents.is_empty())
        .then(|| {
            let graph = editor.graph.as_ref()?;
            let primary = graph.primary(&editor.occurrence).ok()?.body;
            graph
                .assembly_groups(&editor.occurrence)
                .into_iter()
                .find(|group| group.contains(&primary))
        })
        .flatten();
    for (parent, method) in parents {
        let reaches_primary = editor
            .graph
            .as_ref()
            .and_then(|graph| graph.endpoint(&editor.occurrence, &parent).ok())
            .zip(primary_group.as_ref())
            .map(|(parent, group)| group.contains(&parent.body));
        endpoint(ui, editor, "Parent", &parent);
        ui.weak(match method {
            AttachmentMethod::Contact => "Detected from face contact",
            AttachmentMethod::ShaftBore => "Detected from shaft and bore",
            AttachmentMethod::Fastener => "Detected from seated STEP fasteners",
            AttachmentMethod::Explicit => "Selected explicitly",
        });
        match reaches_primary {
            Some(true) => {
                ui.weak("Connected to primary body");
            }
            Some(false) => {
                ui.colored_label(theme::WARNING.color(), "No path to primary body");
            }
            None => {}
        }
    }
    if !links.is_empty() {
        widgets::dialog::disclosure(
            ui,
            &format!("Connections ({})", links.len()),
            ui.id().with(("relationships", owner)),
            false,
            |ui| {
                for (id, kind) in links {
                    object(ui, editor, &format!("{kind}:"), &id);
                }
            },
        );
    }
}

fn endpoint(ui: &mut egui::Ui, editor: &mut Editor, role: &str, endpoint: &Endpoint) {
    let Some(doc) = editor.document() else { return };
    let title = label(&doc, editor.resolved.as_ref(), &editor.occurrence, endpoint);
    if widgets::button::status_link(
        ui,
        &format!("{role}: {title}"),
        theme::ACCENT.color(),
        "Open this endpoint's owner. Pending edits remain available until Apply or Cancel.",
    )
    .clicked()
    {
        navigate(editor, target(endpoint));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoxal::model::identity::InstanceId;

    #[test]
    fn body_relationships_use_the_child_definition_label() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("bracket.xml"), r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um"><solid id="flange" label="Underside flange" geometry="box" size="0.1 0.1 0.1"/><primary body="flange"/></component>"#).unwrap();
        let path = dir.path().join("system.xml");
        std::fs::write(&path, r#"<system schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi"><include id="support" label="Front bracket" ownership="owned" path="bracket.xml"/><primary child="support"/></system>"#).unwrap();
        let editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
        let endpoint = Endpoint::Body {
            path: vec![InstanceId::new("support").unwrap()],
            solid: ObjectId::new("flange").unwrap(),
        };
        let doc = editor.document().unwrap();
        assert_eq!(
            label(
                &doc,
                editor.resolved.as_ref(),
                &editor.occurrence,
                &endpoint
            ),
            "Front bracket / Underside flange"
        );
        assert_eq!(
            label(&doc, None, &editor.occurrence, &endpoint),
            "Front bracket / flange"
        );
    }
}
