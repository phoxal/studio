use super::{Motion, Target, axis, edits, preview, project, stamp};
use crate::{
    app::Editor,
    assembly::Graph,
    construction::{self, cad_canvas, cad_task},
    source::Pose,
    ui::{quantity, theme, widgets},
};
use bevy::math::{DQuat, DVec3, EulerRot};
use bevy_egui::egui;
use std::sync::Arc;

const FIELD_ID: &str = "viewport-transform-values";

pub(super) struct Draft {
    target: Arc<Target>,
    frame: DQuat,
    motion: Motion,
    active: usize,
    unit: (&'static str, f64),
    values: [String; 3],
    delta: Pose,
    error: Option<String>,
    focus: bool,
    inspector: bool,
}

#[derive(Default)]
struct Actions {
    commit: bool,
    cancel: bool,
}

pub(super) fn begin_requested(ui: &egui::Ui) -> bool {
    !ui.ctx().text_edit_focused() && cad_canvas::take_dimension_tab(ui, false).is_some()
}

impl Draft {
    pub(super) fn new(
        ctx: &egui::Context,
        editor: &Editor,
        target: Arc<Target>,
        frame: DQuat,
        handle: usize,
        translation: DVec3,
        angle: f64,
    ) -> Self {
        let motion = if handle < 6 {
            Motion::Move
        } else {
            Motion::Rotate
        };
        let active = if (3..6).contains(&handle) {
            (handle + 1) % 3
        } else {
            handle % 3
        };
        let (unit, values) = match motion {
            Motion::Move => (
                construction::length_display(editor),
                frame.inverse() * translation,
            ),
            Motion::Rotate => (quantity::preferred(ctx, "rad", 1.), axis(active) * angle),
        };
        Self {
            target,
            frame,
            motion,
            active,
            unit,
            values: (values / unit.1).to_array().map(|value| value.to_string()),
            delta: Pose::default(),
            error: None,
            focus: true,
            inspector: false,
        }
    }

    pub(super) fn motion(&self) -> Motion {
        self.motion
    }

    pub(super) fn handle(&self) -> usize {
        self.active + if self.motion == Motion::Rotate { 6 } else { 0 }
    }

    pub(super) fn offset(&self) -> DVec3 {
        if self.motion == Motion::Move {
            DVec3::from_array(self.delta.position)
        } else {
            DVec3::ZERO
        }
    }

    pub(super) fn frame(&self) -> DQuat {
        self.frame
    }

    pub(super) fn use_inspector(&mut self) {
        self.inspector = true;
        self.focus = true;
    }

    pub(super) fn in_inspector(&self) -> bool {
        self.inspector
    }

    fn title(&self) -> &'static str {
        match self.motion {
            Motion::Move => "Move by",
            Motion::Rotate => "Rotate by",
        }
    }

    fn spec(&self, ctx: &egui::Context) -> widgets::numeric::Spec<'static> {
        let step = match self.motion {
            Motion::Move => 0.0001 / self.unit.1,
            Motion::Rotate => 1_f64.to_radians() / self.unit.1,
        };
        let mut spec = widgets::numeric::Spec::for_geometry(ctx, self.unit.0, step);
        spec.show_unit = true;
        spec
    }

    fn fields(&mut self, ui: &mut egui::Ui, width: f32, controls: &mut Actions) {
        let ids = [0, 1, 2].map(|index| egui::Id::new(FIELD_ID).with(index));
        let focusing = self.focus && !ui.input(|input| input.pointer.primary_down());
        if focusing {
            self.focus = false;
            ui.memory_mut(|memory| {
                memory.move_focus(egui::FocusDirection::None);
                memory.request_focus(ids[self.active]);
            });
        } else {
            let focused = cad_canvas::lock_dimension_focus(ui, &ids);
            cad_canvas::cycle_dimensions(ui, &ids, focused, self.active);
        }
        let spec = self.spec(ui.ctx());
        let title = self.title();
        for (index, ((id, name), text)) in ids
            .into_iter()
            .zip(["X", "Y", "Z"])
            .zip(&mut self.values)
            .enumerate()
        {
            let input = widgets::numeric::show(
                ui,
                id,
                &format!("{title} {name}"),
                Some((name, theme::AXES[index])),
                text,
                &spec,
                width,
            );
            if let Some(response) = input.response {
                if response.has_focus() {
                    self.active = index;
                }
                if response.gained_focus() || (focusing && index == self.active) {
                    widgets::tree::select_name(&response, text);
                }
            }
            controls.commit |= input.apply && !input.drag_stopped;
            controls.cancel |= input.cancel;
        }
        cad_canvas::lock_dimension_focus(ui, &ids);
        if let Some(error) = &self.error {
            ui.colored_label(theme::ERROR.color(), error);
        }
        if !egui::Popup::is_any_open(ui.ctx()) {
            controls.cancel |=
                ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            if !ui.ctx().text_edit_focused() && !self.focus {
                controls.commit |= ui
                    .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
            }
        }
    }

    pub(super) fn viewport(
        mut self,
        ui: &mut egui::Ui,
        editor: &mut Editor,
        graph: &mut Option<Graph>,
        guide_bounds: egui::Rect,
    ) -> Option<Self> {
        if self.inspector {
            return Some(self);
        }
        let mut controls = Actions::default();
        let anchor = project(editor, self.target.pivot + self.offset());
        let error_height = self.error.as_ref().map_or(0., |error| {
            let font = egui::TextStyle::Body.resolve(ui.style());
            ui.fonts_mut(|fonts| {
                fonts
                    .layout(error.clone(), font, theme::ERROR.color(), 156.)
                    .size()
                    .y
            }) + ui.spacing().item_spacing.y
        });
        cad_canvas::anchored_avoiding(
            ui,
            editor,
            "viewport-transform",
            anchor,
            egui::vec2(176., 190. + error_height),
            &[guide_bounds.expand(5.)],
            |ui| {
                ui.strong(self.title());
                self.fields(ui, (ui.available_width()).min(156.), &mut controls);
                let ready = self
                    .requested(ui.ctx())
                    .is_ok_and(|delta| delta != Pose::default());
                let actions = cad_task::actions(ui, "Apply", ready);
                controls.commit |= actions.accept;
                controls.cancel |= actions.cancel;
            },
        );
        self.update(ui.ctx(), editor, graph, controls)
    }

    pub(super) fn inspector(mut self, ctx: &egui::Context, editor: &mut Editor) -> Option<Self> {
        if !self.current(editor) {
            editor.spatial.preview = None;
            editor.revision = editor.revision.wrapping_add(1);
            return None;
        }
        let mut open = true;
        let mut controls = Actions::default();
        let mut graph = editor.spatial.preview.take();
        let title = self.title();
        widgets::dialog::object_editor(ctx, "Position & Rotation")
            .route("transform-editor")
            .open(&mut open)
            .show(ctx, |ui| {
                widgets::dialog::body(ui, FIELD_ID, |ui| {
                    ui.strong(super::affected_objects(editor, &self.target));
                    ui.label(title);
                    self.fields(ui, ui.available_width().min(190.), &mut controls);
                });
                let footer = widgets::dialog::Footer {
                    accept: "Apply",
                    enabled: self.requested(ctx).is_ok(),
                    dismiss: "Cancel",
                    remove: None,
                }
                .show(ui);
                controls.commit |= footer.accept;
                controls.cancel |= footer.dismiss;
            });
        controls.cancel |= !open;
        let draft = self.update(ctx, editor, &mut graph, controls);
        editor.spatial.preview = graph;
        draft
    }

    fn requested(&self, ctx: &egui::Context) -> Result<Pose, String> {
        let spec = self.spec(ctx);
        let parse = |index: usize| {
            spec.parse(&self.values[index])
                .map(|value| value * self.unit.1)
                .map_err(|error| format!("{} · {error}", ["X", "Y", "Z"][index]))
        };
        let values = DVec3::new(parse(0)?, parse(1)?, parse(2)?);
        if !values.is_finite() {
            return Err("Enter a finite transform".into());
        }
        if self.motion == Motion::Move {
            return Ok(Pose {
                position: (self.frame * values).to_array(),
                ..Pose::default()
            });
        }
        let turn = std::f64::consts::TAU;
        let angles = values % DVec3::splat(turn);
        if angles == DVec3::ZERO {
            return Ok(Pose::default());
        }
        let rotation = self.frame
            * DQuat::from_euler(EulerRot::XYZ, angles.x, angles.y, angles.z)
            * self.frame.inverse();
        Ok(Pose {
            position: (self.target.pivot - rotation * self.target.pivot).to_array(),
            rotation: rotation.to_array(),
        })
    }

    fn update(
        mut self,
        ctx: &egui::Context,
        editor: &mut Editor,
        graph: &mut Option<Graph>,
        controls: Actions,
    ) -> Option<Self> {
        if controls.cancel || !self.current(editor) {
            *graph = None;
            editor.revision = editor.revision.wrapping_add(1);
            return None;
        }
        let result = self.requested(ctx).and_then(|next| {
            if next != self.delta || controls.commit {
                if next == Pose::default() {
                    *graph = None;
                } else {
                    let edits = edits(editor, &self.target, next)?;
                    if controls.commit {
                        editor.apply(&edits)?;
                        construction::refresh_clean(editor);
                        *graph = None;
                    } else {
                        *graph = Some(preview(editor, &edits)?);
                    }
                }
                self.delta = next;
                editor.revision = editor.revision.wrapping_add(1);
            }
            Ok(())
        });
        match result {
            Ok(()) if controls.commit => None,
            Ok(()) => {
                if self.error.take().is_some() {
                    ctx.request_repaint();
                }
                Some(self)
            }
            Err(error) => {
                self.focus |= controls.commit;
                if self.error.as_ref() != Some(&error) {
                    self.error = Some(error);
                    ctx.request_repaint();
                }
                Some(self)
            }
        }
    }

    fn current(&self, editor: &Editor) -> bool {
        stamp(editor).is_ok_and(|found| found == self.target.stamp)
    }
}
