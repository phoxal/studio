//! A press belongs to one control and one execution. The worker's short device
//! lease also stops motion requests if a window disappears or the UI stalls.
use super::{Editor, Mode, egui};
use crate::{
    assembly::Address,
    run::{
        input::{Input, RENEW},
        live_inspector::Direct,
    },
    ui::controller::{PressSource, held_input},
};
use std::collections::BTreeMap;

pub(crate) struct Press {
    owner: egui::Id,
    viewport: egui::ViewportId,
    source: PressSource,
    pub(crate) label: String,
    visible: bool,
}

pub(super) fn release(editor: &mut Editor) {
    if let Err(error) = editor.run.release_input() {
        editor.fail(error);
    }
}

/// Interrupt any active hold before a focused widget or the workspace consumes
/// Escape to close an editor or clear a selection.
pub(crate) fn interrupt_hold(ctx: &egui::Context, editor: &mut Editor) {
    if (editor.run.input.is_some() || editor.run.live_controls.holding())
        && ctx.input_mut(|input| input.consume_key(input.modifiers, egui::Key::Escape))
    {
        release(editor);
    }
}

pub(crate) fn finish_frame(ctx: &egui::Context, editor: &mut Editor) {
    if let Some(press) = editor.run.input.as_mut().and_then(Input::control)
        && press.viewport == ctx.viewport_id()
        && (!std::mem::take(&mut press.visible)
            || editor.run.state.resetting
            || editor.run.replay.active()
            || editor.run.editing_start
            || ctx.input(|i| !i.focused))
    {
        release(editor);
    }
}

/// A new press can start the starter room. A held key surviving a reset,
/// focus change or pause cannot acquire a fresh command lease.
pub(super) fn hold(
    ui: &egui::Ui,
    editor: &mut Editor,
    response: &egui::Response,
    make_commands: impl FnOnce() -> BTreeMap<Address, Direct>,
    label: &str,
    start_on_press: bool,
) -> bool {
    let previous = editor
        .run
        .input
        .as_mut()
        .and_then(Input::control)
        .filter(|press| press.owner == response.id && press.viewport == ui.ctx().viewport_id())
        .map(|press| press.source);
    let running = editor.run.state.mode == Mode::Running && !editor.run.preparing;
    let starting = start_on_press && editor.run.state.mode == Mode::Stopped;
    let Some(source) = held_input(ui, response, previous).filter(|_| {
        (running || starting)
            && !editor.run.replay.active()
            && !editor.run.editing_start
            && !editor.run.state.resetting
            && !crate::ui::modal::blocks_owner(editor)
    }) else {
        if previous.is_some() {
            release(editor);
        }
        return false;
    };
    if previous.is_none() && (editor.run.input.is_some() || editor.run.preparing) {
        return false;
    }
    let commands = make_commands();
    if commands.is_empty() {
        if previous.is_some() {
            release(editor);
        }
        return false;
    }
    if previous.is_none() {
        if starting && let Err(error) = super::restart(editor) {
            editor.fail(error);
            return false;
        }
        editor.run.input = Some(Input::desktop(
            Press {
                owner: response.id,
                viewport: ui.ctx().viewport_id(),
                source,
                label: label.into(),
                visible: true,
            },
            commands.clone(),
        ));
    }
    let Some(press) = editor.run.input.as_mut().and_then(Input::control) else {
        return false;
    };
    press.visible = true;
    ui.ctx().request_repaint_after(RENEW);
    if starting && editor.run.preparing {
        return true;
    }
    match editor.run.renew_input(Some(&commands)) {
        Ok(active) => active,
        Err(error) => {
            release(editor);
            editor.fail(error);
            false
        }
    }
}
