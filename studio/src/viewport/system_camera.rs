//! Camera framing and tracking follow one captured robot without changing the simulation.

use super::{FrameTarget, frame, runtime};
use crate::app::Editor;
use crate::assembly::Address;
use crate::resolution::Occurrence;
use crate::run::Prepared;
use crate::run_ui::{Selection, inspector};
use crate::ui::{icons::Icon, widgets};
use bevy_egui::egui;
use phoxal::model::identity::{ExecutionIdentity, InstanceId};

pub(crate) struct Follow {
    identity: ExecutionIdentity,
    scope: Vec<InstanceId>,
    anchor: Address,
    position: [f64; 3],
}

fn robots(prepared: &Prepared) -> impl Iterator<Item = &Occurrence> {
    let root = &prepared.root;
    root.occurrences.iter().filter(|occurrence| {
        let scope = &occurrence.path.instances;
        scope.len() <= 1
            && (root
                .system_owner(scope)
                .is_some_and(|owner| owner.path == occurrence.path)
                || scope
                    .first()
                    .is_some_and(|id| prepared.subjects.contains(id)))
    })
}

fn target<'a>(editor: &Editor, prepared: &'a Prepared) -> Option<&'a [InstanceId]> {
    let selected = inspector(editor)
        .selection
        .as_ref()
        .filter(|s| !matches!(s, Selection::Environment))
        .map(Selection::scope);
    let primary = prepared
        .root
        .world
        .as_ref()
        .and_then(|w| w.primary.as_ref())
        .or(editor.run.subject.as_ref())
        .map(std::slice::from_ref);
    let owner =
        |scope: &[InstanceId]| robots(prepared).find(|o| scope.starts_with(&o.path.instances));
    selected
        .and_then(owner)
        .or_else(|| primary.and_then(owner))
        .or_else(|| {
            let mut candidates = robots(prepared);
            let first = candidates.next()?;
            candidates.next().is_none().then_some(first)
        })
        .map(|o| o.path.instances.as_slice())
}

fn follow(editor: &mut Editor, scope: Vec<InstanceId>) {
    let Some((prepared, observation)) = editor.displayed_capture() else {
        return;
    };
    let Ok(primary) = prepared.graph.primary(&scope) else {
        return;
    };
    let Some(pose) = observation.poses.get(&primary.body) else {
        return;
    };
    let following = Follow {
        identity: observation.identity.clone(),
        scope: scope.clone(),
        anchor: primary.body,
        position: pose.position,
    };
    let distance = editor.view.distance;
    frame(editor, FrameTarget::System(scope));
    editor.view.distance = distance;
    editor.system_follow = Some(following);
}

pub(crate) fn update(editor: &mut Editor) {
    let Some(mut follow) = editor.system_follow.take() else {
        return;
    };
    if !runtime(editor) {
        return;
    }
    let Some((_, observation)) = editor.displayed_capture() else {
        return;
    };
    if observation.identity != follow.identity {
        return;
    }
    let Some(pose) = observation.poses.get(&follow.anchor) else {
        return;
    };
    let position = pose.position;
    for (axis, coordinate) in position.into_iter().enumerate() {
        editor.view.pivot[axis] += coordinate - follow.position[axis];
    }
    follow.position = position;
    editor.system_follow = Some(follow);
}

pub(crate) fn following_name(editor: &Editor) -> Option<&str> {
    let follow = editor.system_follow.as_ref()?;
    let (prepared, _) = editor.displayed_capture()?;
    prepared.graph.named_scope(&follow.scope)
}

pub(crate) fn follow_available(editor: &Editor, id: &InstanceId) -> bool {
    runtime(editor)
        && editor.displayed_capture().is_some_and(|(prepared, obs)| {
            let scope = std::slice::from_ref(id);
            prepared.subjects.contains(id)
                && prepared
                    .graph
                    .primary(scope)
                    .is_ok_and(|primary| obs.poses.contains_key(&primary.body))
        })
}

/// Follow the explicitly controlled robot even if a different body is selected.
pub(crate) fn follow_control(ui: &mut egui::Ui, editor: &mut Editor, id: &InstanceId) {
    let active = editor
        .system_follow
        .as_ref()
        .is_some_and(|f| f.scope == std::slice::from_ref(id));
    let (label, help) = if active {
        ("Stop tracking", "Keep this view as the robot moves away.")
    } else {
        (
            "Track controlled robot",
            "Follow this robot while you drive. Orbit, zoom and pan still work.",
        )
    };
    if widgets::button::toolbar_icon(ui, Icon::Locate, label, help, Some(active), true).clicked() {
        if active {
            editor.system_follow = None;
        } else {
            follow(editor, vec![id.clone()]);
        }
    }
}

pub(crate) fn toolbar(ui: &mut egui::Ui, editor: &mut Editor) {
    let Some((prepared, observation)) = editor.displayed_capture().filter(|_| runtime(editor))
    else {
        return;
    };
    if robots(prepared).next().is_none() {
        return;
    }
    let target = target(editor, prepared).map(|scope| {
        let name = prepared.graph.scope_name(scope).to_owned();
        let can_follow = prepared
            .graph
            .primary(scope)
            .is_ok_and(|primary| observation.poses.contains_key(&primary.body));
        (scope.to_vec(), name, can_follow)
    });
    let following = editor.system_follow.as_ref().map(|follow| {
        (
            follow.scope.clone(),
            prepared.graph.scope_name(&follow.scope).to_owned(),
        )
    });
    let label = if following.is_some() {
        "Following"
    } else {
        "Robot view"
    };
    let help = following.as_ref().map_or_else(
        || "Frame a robot or follow it as it moves.".to_owned(),
        |(_, name)| format!("Following {name}. Change the outside view."),
    );
    let contents = |ui: &mut egui::Ui| {
        use widgets::submenu as menu;
        if let Some((scope, name, can_follow)) = &target {
            menu::section(ui, name);
            if menu::command(
                ui,
                Icon::Focus,
                "Frame robot",
                "",
                true,
                "Fit this robot in the viewport and stop following.",
            ) {
                editor.system_follow = None;
                frame(editor, FrameTarget::System(scope.clone()));
            }
            if !following
                .as_ref()
                .is_some_and(|(active, _)| active == scope)
                && menu::command(
                    ui,
                    Icon::Navigation,
                    "Follow robot",
                    "",
                    *can_follow,
                    if *can_follow {
                        "Keep this robot in view while you orbit, pan or zoom."
                    } else {
                        "Choose a robot with a primary body to follow."
                    },
                )
            {
                follow(editor, scope.clone());
            }
        } else {
            menu::section(ui, "Select a robot in the room.");
        }
        if let Some((_, name)) = &following
            && menu::command(
                ui,
                Icon::Close,
                "Stop following",
                "",
                true,
                &format!("Stop following {name} and keep the current view."),
            )
        {
            editor.system_follow = None;
        }
    };
    if ui.available_width() < 245. {
        widgets::button::toolbar_menu(ui, Icon::System, label, &help, true, contents);
    } else {
        let trigger = widgets::button::chrome_menu(ui, Icon::System, label, &help);
        widgets::submenu::popup(&trigger, contents);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewport::fit_all;
    use crate::{documents::DocumentSession, run};
    use phoxal::model::identity::RunGeneration;
    use std::{fs, sync::Arc, sync::atomic::AtomicBool};

    #[test]
    fn system_follow_uses_the_selected_system_and_preserves_user_camera_motion() {
        let project = tempfile::tempdir().unwrap();
        fs::write(project.path().join("component.xml"), r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Chassis"><solid id="body" geometry="box" size="0.2 0.1 0.1"/><primary body="body"/></component>"#).unwrap();
        fs::write(project.path().join("system.xml"), r#"<system schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi" name="Robot"><include id="chassis" ownership="owned" path="component.xml"/><primary child="chassis"/></system>"#).unwrap();
        let path = project.path().join("scene.xml");
        fs::write(&path, r#"<scene schema="1" uid="uid://phnrkn5cqzfpdoqbgqqilbgx7m" name="Test station"><include id="left" ownership="owned" path="system.xml"/><include id="right" ownership="owned" path="system.xml" position="4 0 0"/></scene>"#).unwrap();
        let prepared = Prepared::capture(&path, &AtomicBool::new(false)).unwrap();
        let simulation = run::Simulation::new(prepared.clone(), RunGeneration::INITIAL).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(path).unwrap());
        editor.canvas = egui::Rect::from_min_size(egui::pos2(210., 90.), egui::vec2(740., 430.));
        editor.run.state = run::Readout {
            mode: run::Mode::Paused,
            resetting: false,
            prepared: Some(prepared.clone()),
            observation: Some(Arc::new(simulation.observation())),
            error: None,
            pacing: run::Pacing::Realtime,
        };
        assert!(target(&editor, &prepared).is_none());
        let right = InstanceId::new("right").unwrap();
        let primary = prepared
            .graph
            .primary(std::slice::from_ref(&right))
            .unwrap();
        let selection = Selection::Solid(primary.body.clone());
        editor.run.inspector.selection = Some(selection.clone());
        assert_eq!(
            target(&editor, &prepared),
            Some(std::slice::from_ref(&right))
        );

        fit_all(&mut editor);
        let full_distance = editor.view.distance;
        frame(&mut editor, FrameTarget::System(vec![right.clone()]));
        let robot_distance = editor.view.distance;
        assert!(robot_distance < full_distance / 2.);
        editor.view.distance *= 1.2;
        follow(&mut editor, vec![right.clone()]);
        assert_eq!(editor.view.distance, robot_distance * 1.2);
        assert!((editor.view.pivot[0] - 4.).abs() < 0.0001);
        assert_eq!(editor.run.inspector.selection, Some(selection));

        editor.view.yaw += 0.5;
        editor.view.distance *= 1.4;
        editor.view.pivot[1] += 0.1;
        let user_view = editor.view.clone();
        editor.run.inspector.selection = Some(Selection::Environment);
        let obs = Arc::make_mut(editor.run.state.observation.as_mut().unwrap());
        obs.poses.get_mut(&primary.body).unwrap().position[0] += 0.8;
        update(&mut editor);
        update(&mut editor);
        assert!((editor.view.pivot[0] - user_view.pivot[0] - 0.8).abs() < 0.0001);
        assert_eq!(editor.view.pivot[1], user_view.pivot[1]);
        assert_eq!(editor.view.distance, user_view.distance);
        assert_eq!(editor.view.yaw, user_view.yaw);
        assert!(editor.system_follow.is_some());

        let obs = Arc::make_mut(editor.run.state.observation.as_mut().unwrap());
        obs.identity.generation = obs.identity.generation.successor().unwrap();
        let pivot = editor.view.pivot;
        update(&mut editor);
        assert!(editor.system_follow.is_none());
        assert_eq!(editor.view.pivot, pivot);

        follow(&mut editor, vec![right]);
        fit_all(&mut editor);
        assert!(editor.system_follow.is_none());
        assert!(!editor.dirty());
    }
}
