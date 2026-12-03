//! Temporary Design viewport for inspecting or choosing System setting references.
use super::{activity::Activity, *};
use crate::{
    assembly::Address,
    camera::View,
    source::{Endpoint, Geometry, Solid},
};
use phoxal::model::identity::{InstanceId, SourceDigest};
use std::path::PathBuf;

#[derive(Clone, Copy)]
pub(super) enum Filter {
    Solid,
    Cylinder,
    CollisionCylinder,
    Parameter,
}

impl Filter {
    pub(super) fn accepts(self, solid: &Solid) -> bool {
        match self {
            Self::Solid => true,
            Self::Cylinder => matches!(solid.geometry, Geometry::Cylinder { .. }),
            Self::CollisionCylinder => solid.collision_cylinders().next().is_some(),
            Self::Parameter => {
                matches!(&solid.geometry, Geometry::Cad(cad) if !cad.parameters.is_empty())
            }
        }
    }
}

enum Operation {
    Reveal {
        bodies: Vec<Address>,
        description: String,
    },
    Pick {
        filter: Filter,
        guidance: &'static str,
        reply: egui::Id,
    },
}

pub(super) struct Task {
    source: PathBuf,
    scope: Vec<InstanceId>,
    revision: SourceDigest,
    setting: String,
    return_view: View,
    operation: Operation,
    framed: bool,
    hover: Option<Address>,
    rejected: bool,
}

pub(crate) enum BodyRole {
    Focused,
    Eligible,
    Context,
}

impl Task {
    fn current(&self, editor: &Editor) -> bool {
        editor.active.as_ref() == Some(&self.source)
            && editor.occurrence == self.scope
            && editor
                .document()
                .is_some_and(|doc| doc.digest() == self.revision)
    }
}

fn begin(editor: &mut Editor, setting: String, operation: Operation) {
    let (Some(source), Some(document)) = (editor.active.clone(), editor.document()) else {
        return;
    };
    if Activity::current(editor) != Activity::Develop || document.kind() != Kind::System {
        return;
    }
    Activity::Design.select(editor);
    if Activity::current(editor) == Activity::Design {
        editor.activity.setting_geometry = Some(Task {
            source,
            scope: editor.occurrence.clone(),
            revision: document.digest(),
            setting,
            return_view: editor.view.clone(),
            operation,
            framed: false,
            hover: None,
            rejected: false,
        });
    }
}

pub(super) fn reveal_bodies<'a>(
    editor: &Editor,
    endpoints: impl IntoIterator<Item = &'a Endpoint>,
) -> Option<Vec<Address>> {
    let graph = editor.graph.as_ref()?;
    endpoints
        .into_iter()
        .map(|endpoint| {
            let Endpoint::Body { path, solid } = endpoint else {
                return None;
            };
            let address = Address {
                scope: editor.occurrence.iter().chain(path).cloned().collect(),
                object: solid.clone(),
            };
            graph.bodies.contains_key(&address).then_some(address)
        })
        .collect()
}

pub(super) fn reveal(
    editor: &mut Editor,
    setting: String,
    description: String,
    bodies: Vec<Address>,
) {
    begin(
        editor,
        setting,
        Operation::Reveal {
            bodies,
            description,
        },
    );
}

pub(super) fn pick(
    editor: &mut Editor,
    setting: String,
    filter: Filter,
    guidance: &'static str,
    reply: egui::Id,
) {
    begin(
        editor,
        setting,
        Operation::Pick {
            filter,
            guidance,
            reply,
        },
    );
}

pub(super) fn active(editor: &Editor) -> bool {
    Activity::current(editor) == Activity::Design && editor.activity.setting_geometry.is_some()
}

pub(super) fn reconcile(editor: &mut Editor) {
    if let Some(task) = &editor.activity.setting_geometry {
        if Activity::current(editor) != Activity::Design {
            editor.activity.setting_geometry = None;
        } else if !task.current(editor) {
            editor.activity.setting_geometry = None;
            editor.pending_frame = None;
        }
    }
}

pub(super) fn finish(editor: &mut Editor) {
    if dismiss(editor) {
        Activity::Develop.select(editor);
    }
}

pub(super) fn dismiss(editor: &mut Editor) -> bool {
    if let Some(task) = editor.activity.setting_geometry.take() {
        editor.pending_frame = None;
        editor.view = task.return_view;
        true
    } else {
        false
    }
}

pub(super) fn toolbar(ui: &mut egui::Ui, editor: &mut Editor) {
    let Some(task) = &editor.activity.setting_geometry else {
        return;
    };
    let (action, help) = match &task.operation {
        Operation::Reveal { description, .. } => ("Back to setting", description.as_str()),
        Operation::Pick { guidance, .. } => ("Cancel pick", *guidance),
    };
    let finish_requested = egui::Panel::top("setting-geometry-toolbar")
        .frame(
            widgets::surface::Surface::Chrome
                .frame()
                .inner_margin(egui::Margin::symmetric(12, 6)),
        )
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let back = widgets::button::action(ui, action, widgets::Action::Ordinary, true)
                    .on_hover_text("Return to Develop. Esc.")
                    .clicked();
                ui.separator();
                ui.strong(&task.setting);
                ui.separator();
                if task.rejected {
                    ui.colored_label(
                        theme::WARNING.color(),
                        "This pick can’t supply the setting. Choose a highlighted Solid.",
                    );
                } else {
                    ui.weak(help);
                }
                back
            })
            .inner
        })
        .inner;
    if finish_requested {
        finish(editor);
    }
}

pub(super) fn frame(editor: &mut Editor) {
    let Some(task) = &mut editor.activity.setting_geometry else {
        return;
    };
    if task.framed {
        return;
    }
    task.framed = true;
    match &task.operation {
        Operation::Reveal { bodies, .. } => {
            let bodies = bodies.clone();
            crate::viewport::fit_bodies(editor, bodies);
        }
        Operation::Pick { .. } => crate::viewport::fit_all(editor),
    }
}

fn eligible_endpoint(editor: &Editor, filter: Filter, address: &Address) -> Option<Endpoint> {
    let path = address.scope.strip_prefix(editor.occurrence.as_slice())?;
    let body = editor.graph.as_ref()?.bodies.get(address)?;
    (!path.is_empty() && filter.accepts(&body.solid)).then(|| Endpoint::Body {
        path: path.to_vec(),
        solid: address.object.clone(),
    })
}

pub(super) fn canvas(editor: &mut Editor, response: &egui::Response, ctx: &egui::Context) {
    let Some(Task {
        operation: Operation::Pick { filter, reply, .. },
        ..
    }) = &editor.activity.setting_geometry
    else {
        return;
    };
    let (filter, reply) = (*filter, *reply);
    let cursor = if response.clicked() {
        response.interact_pointer_pos()
    } else {
        response.hover_pos()
    };
    let target = cursor.and_then(|position| {
        let hit = crate::viewport::surface(editor, position)?;
        let endpoint = eligible_endpoint(editor, filter, &hit.body)?;
        Some((hit.body, endpoint))
    });
    if response.clicked() && !crate::ui::click_modifiers(ctx, response).alt {
        if let Some((_, endpoint)) = target {
            ctx.data_mut(|data| data.insert_temp(reply, Some(endpoint)));
            finish(editor);
            return;
        }
        if let Some(task) = &mut editor.activity.setting_geometry {
            task.rejected = true;
        }
    }
    if let Some(task) = &mut editor.activity.setting_geometry {
        task.hover = target.map(|(address, _)| address);
    }
}

pub(crate) fn highlighted(editor: &Editor, address: &Address) -> Option<bool> {
    let task = editor
        .activity
        .setting_geometry
        .as_ref()
        .filter(|_| active(editor))?;
    Some(match &task.operation {
        Operation::Reveal { bodies, .. } => bodies.contains(address),
        Operation::Pick { .. } => task.hover.as_ref() == Some(address),
    })
}

pub(crate) fn body_role(editor: &Editor, address: &Address) -> Option<BodyRole> {
    let task = editor
        .activity
        .setting_geometry
        .as_ref()
        .filter(|_| active(editor))?;
    Some(match &task.operation {
        Operation::Reveal { bodies, .. } if bodies.contains(address) => BodyRole::Focused,
        Operation::Pick { .. } if task.hover.as_ref() == Some(address) => BodyRole::Focused,
        Operation::Pick { filter, .. } if eligible_endpoint(editor, *filter, address).is_some() => {
            BodyRole::Eligible
        }
        _ => BodyRole::Context,
    })
}

pub(super) fn captions(ui: &egui::Ui, editor: &Editor) {
    let Some(graph) = &editor.graph else { return };
    let painter = ui.painter().with_clip_rect(editor.canvas);
    for body in crate::viewport::bodies(editor) {
        if highlighted(editor, &body.address) != Some(true) {
            continue;
        }
        let Some(bounds) = crate::viewport::projected_bounds(editor, &body)
            .filter(|bounds| bounds.intersects(editor.canvas))
        else {
            continue;
        };
        let label = graph.named_scope(&body.address.scope).map_or_else(
            || body.address.to_string(),
            |name| format!("{name} / {}", body.address.object),
        );
        let galley = painter.layout_no_wrap(
            label,
            crate::ui::typography::semibold(11.),
            theme::TEXT.color(),
        );
        let size = galley.size() + egui::vec2(16., 8.);
        let inset = editor.canvas.shrink(8.);
        let area = egui::Rect::from_center_size(
            inset.clamp(bounds.center_top() - egui::vec2(0., 11. + size.y * 0.5)),
            size,
        );
        let area = area.translate(inset.clamp(area.min) - area.min);
        let area = area.translate(inset.clamp(area.max) - area.max);
        crate::ui::annotations::paint(&painter, area, || {
            let anchor = inset.clamp(bounds.center_top() + egui::vec2(0., bounds.height() * 0.16));
            painter.line_segment(
                [area.center_bottom(), anchor],
                egui::Stroke::new(1., theme::ACCENT.color()),
            );
            painter.circle_filled(anchor, 2., theme::ACCENT.color());
            painter.rect_filled(area, 5., theme::SURFACE.color());
            painter.rect_stroke(
                area,
                5.,
                egui::Stroke::new(1., theme::ACCENT.color()),
                egui::StrokeKind::Inside,
            );
            painter.galley(
                area.center() - galley.size() * 0.5,
                galley,
                theme::TEXT.color(),
            );
        });
    }
}
