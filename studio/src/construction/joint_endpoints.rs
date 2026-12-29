//! Select and replace the two local Solid references for a Joint.
use super::{Editor, JointForm, egui, start_joint, theme, tool_panel};
use crate::source::{Definition, Solid, SourceDocument};
use crate::viewport::SurfaceHit;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum End {
    Reference,
    Connected,
}

impl End {
    const BOTH: [Self; 2] = [Self::Reference, Self::Connected];

    fn role(self) -> &'static str {
        match self {
            Self::Reference => "Reference Solid",
            Self::Connected => "Connected Solid",
        }
    }

    fn pick_label(self) -> &'static str {
        match self {
            Self::Reference => "Pick reference surface",
            Self::Connected => "Pick connected surface",
        }
    }

    fn prompt(self) -> &'static str {
        match self {
            Self::Reference => "Choose a surface on the Reference Solid.",
            Self::Connected => "Choose a surface on a different Solid.",
        }
    }

    pub(super) fn other(self, form: &JointForm) -> &Solid {
        match self {
            Self::Reference => &form.b,
            Self::Connected => &form.a,
        }
    }
}

pub(super) fn picker(root: &mut egui::Ui, editor: &mut Editor) {
    let Some(document) = editor.document() else {
        return;
    };
    let Some(first) = editor.construction.connect_pick.as_mut() else {
        return;
    };
    let picking = if first.is_some() {
        End::Connected
    } else {
        End::Reference
    };
    let cancel = tool_panel::panel(
        root,
        "Create Joint",
        tool_panel::Context::Pick,
        "Joint",
        |ui| {
            tool_panel::body(ui, |ui| {
                let reference = first
                    .as_ref()
                    .map(|reference| document.object_name(reference.id()));
                if tool_panel::selection(
                    ui,
                    End::Reference.role(),
                    reference.as_deref().unwrap_or(End::Reference.pick_label()),
                    true,
                    picking == End::Reference,
                ) {
                    *first = None;
                    editor.construction.connect_feedback = None;
                }
                tool_panel::selection(
                    ui,
                    End::Connected.role(),
                    End::Connected.pick_label(),
                    first.is_some(),
                    picking == End::Connected,
                );
                if let Some(message) = &editor.construction.connect_feedback {
                    ui.colored_label(theme::WARNING.color(), message);
                } else {
                    ui.weak(picking.prompt());
                }
            });
            tool_panel::actions(ui, "Create Joint", false).cancel
        },
    );
    let ctx = root.ctx();
    if cancel
        || (!ctx.text_edit_focused()
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)))
    {
        super::cancel(editor);
    }
}

pub(super) fn review(ui: &mut egui::Ui, document: &SourceDocument, form: &mut JointForm) {
    let names = [
        document.object_name(&form.a.id),
        document.object_name(&form.b.id),
    ];
    for (end, name) in End::BOTH.into_iter().zip(names) {
        if tool_panel::selection(
            ui,
            end.role(),
            &name,
            !form.reference.picking(),
            form.endpoint_pick == Some(end),
        ) {
            form.endpoint_pick = Some(end);
            form.error = None;
        }
    }
    if let Some(end) = form.endpoint_pick {
        ui.weak(end.prompt());
        if ui.button("Back to review").clicked() {
            form.endpoint_pick = None;
            form.error = None;
        }
    }
}

pub(super) fn replacing(editor: &Editor) -> bool {
    editor.construction.joint.as_ref().is_some_and(|form| {
        form.endpoint_pick.is_some() && editor.active.as_ref() == Some(&form.source)
    })
}

pub(super) fn fixed_surface(editor: &Editor) -> Option<&SurfaceHit> {
    let form = editor.construction.joint.as_ref()?;
    let index = match form.endpoint_pick? {
        End::Reference => 1,
        End::Connected => 0,
    };
    form.surfaces[index].as_ref()
}

pub(super) fn compatible(editor: &Editor, hit: &SurfaceHit, other: &Solid) -> Result<(), String> {
    if hit.body.scope != editor.occurrence {
        return Err("Choose a surface on a Solid in this Component.".into());
    }
    if hit.id == other.id {
        return Err("Choose a different Solid for this reference.".into());
    }
    Ok(())
}

pub(super) fn replace(editor: &mut Editor, hit: Option<SurfaceHit>) {
    let Some(mut form) = editor.construction.joint.take() else {
        return;
    };
    let Some(end) = form.endpoint_pick else {
        editor.construction.joint = Some(form);
        return;
    };
    let candidate = hit
        .ok_or_else(|| "Choose a visible surface.".to_owned())
        .and_then(|hit| {
            compatible(editor, &hit, end.other(&form))?;
            let document = editor.document().ok_or("The Component is closed.")?;
            if document.digest() != form.revision {
                return Err("The Component changed. Cancel and start a new Joint.".into());
            }
            let Definition::Assembly(component) = document.definition() else {
                return Err("Choose a Solid in this Component.".into());
            };
            let solid = component
                .solids
                .iter()
                .find(|solid| solid.id == hit.id)
                .ok_or("Choose a Solid in this Component.")?;
            Ok((solid.clone(), hit))
        });
    let (solid, hit) = match candidate {
        Ok(candidate) => candidate,
        Err(message) => {
            form.error = Some(message);
            editor.construction.joint = Some(form);
            return;
        }
    };
    let (a, b) = match end {
        End::Reference => {
            form.surfaces[0] = Some(hit);
            (solid, form.b)
        }
        End::Connected => {
            form.surfaces[1] = Some(hit);
            (form.a, solid)
        }
    };
    start_joint(editor, a, b, form.surfaces);
    if let Some(updated) = &mut editor.construction.joint {
        updated.kind = form.kind;
        updated.align = form.align && updated.aligned.is_some();
        updated.limited = form.limited;
        updated.precision_open = form.precision_open;
        updated
            .fields
            .values
            .extend(form.fields.values.into_iter().filter(|(key, _)| {
                key.starts_with("construction.minimum@") || key.starts_with("construction.maximum@")
            }));
    }
}
