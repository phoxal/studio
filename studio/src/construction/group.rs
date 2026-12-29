//! Multi-selection already moves parts together. Grouping is the explicit
//! shortcut for keeping their relative poses fixed when simulation starts.
use super::{Editor, Joint, JointKind, Primary, egui, id, mechanics, selected, widgets};
use crate::ui::icons::Icon;
use std::collections::BTreeSet;

pub(crate) fn command(ui: &mut egui::Ui, editor: &mut Editor) {
    if editor.construction.additional.is_empty() || super::joint_component(editor).is_none() {
        return;
    }
    if widgets::submenu::command(
        ui,
        Icon::Connect,
        "Group with fixed joints",
        "",
        editor.editable() && !editor.edit_in_progress(),
        "Keep these solids together during simulation. Their shapes and existing joints stay separate.",
    ) && let Err(error) = group(editor)
    {
        editor.fail(error);
    }
}

fn group(editor: &mut Editor) -> Result<(), String> {
    let doc = super::joint_component(editor).ok_or("Select solids within a component.")?;
    let component = crate::prototype::component(&doc)?;
    let mut solids = component
        .solids
        .iter()
        .filter(|s| selected(editor, &s.id))
        .collect::<Vec<_>>();
    if solids.len() < 2 || solids.len() != editor.construction.additional.len() + 1 {
        return Err("Select two or more local solids.".into());
    }
    solids.sort_by_key(|s| !matches!(&component.primary,Some(Primary::Body(id)) if id==&s.id));
    let graph = editor
        .graph
        .as_ref()
        .ok_or("Wait for the component to load.")?;
    let groups = graph.assembly_groups(&editor.occurrence);
    let mut connected = BTreeSet::new();
    for solid in &solids {
        let body = crate::assembly::Address {
            scope: editor.occurrence.clone(),
            object: solid.id.clone(),
        };
        let index = groups
            .iter()
            .position(|group| group.contains(&body))
            .ok_or("Select a solid with a physical body.")?;
        if !connected.insert(index) {
            return Err(format!(
                "“{}” is already connected to another selected solid. Select just one solid from each mechanism.",
                doc.object_name(&solid.id)
            ));
        }
    }
    let base = solids[0];
    let mut edits = Vec::new();
    for other in &solids[1..] {
        let [frame_a, frame_b] =
            mechanics::joint_frames(base.pose, other.pose, other.pose.position)?;
        let joint = Joint {
            id: id("joint"),
            kind: JointKind::Fixed,
            a: base.id.clone(),
            b: other.id.clone(),
            frame_a,
            frame_b,
            collide: false,
            axis: [0., 0., 1.],
            initial: 0.,
            limits: None,
            actuation: None,
            encoder: None,
            brake: None,
            mechanics: None,
        };
        super::add_named_joint(&doc, &mut edits, joint);
    }
    super::apply_joint_edits(editor, edits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        documents::DocumentSession,
        source::{Definition, Edit, Pose},
        ui_qualification as ui,
    };
    use phoxal::model::identity::ObjectId;

    #[test]
    fn grouping_three_parts_keeps_the_axle_free_and_their_poses_intact() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("component.xml");
        std::fs::write(&path,r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Chassis">
        <solid id="side" geometry="box" size="0.08 0.01 0.04" position="0 -0.035 0.015"/>
        <solid id="floor" geometry="box" size="0.08 0.06 0.01"/>
        <solid id="case" geometry="box" size="0.02 0.02 0.025" position="0 0.04 0" rotation="0 0 0.7071067811865475 0.7071067811865475"/>
        <solid id="wheel" geometry="cylinder" radius="0.016" length="0.01" position="0 0.055 0"/>
        <primary body="floor"/>
        <joint id="axle" kind="rotational" a="case" b="wheel" frame_a="0.015 0 0"/>
        </component>"#).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(&path).unwrap());
        let before = editor.document().unwrap();
        assert!(before.is_valid(), "{:?}", before.issues());
        let bodies = |editor: &Editor| {
            editor
                .graph
                .as_ref()
                .unwrap()
                .bodies
                .values()
                .map(|b| b.pose)
                .collect::<Vec<Pose>>()
        };
        let original = bodies(&editor);
        let select = |e: &mut Editor, names: &[&str]| {
            for (i, name) in names.iter().enumerate() {
                crate::construction::select(e, ObjectId::new(*name).unwrap(), i != 0);
            }
        };
        select(&mut editor, &["case", "wheel", "side"]);
        assert!(
            group(&mut editor)
                .unwrap_err()
                .contains("already connected")
        );
        assert_eq!(editor.document().unwrap().digest(), before.digest());
        select(&mut editor, &["side", "floor", "case"]);
        let ctx = ui::context();
        ui::click(&ctx, &mut editor, "Add to Joints");
        ui::click(&ctx, &mut editor, "Group with fixed joints");
        let applied = editor.document().unwrap();
        let Definition::Assembly(c) = applied.definition() else {
            panic!()
        };
        assert_eq!(c.joints.len(), 3, "{:?}", editor.error);
        assert!(
            c.joints
                .iter()
                .filter(|j| j.kind == JointKind::Fixed)
                .all(|j| j.a.as_str() == "floor" && !j.collide)
        );
        assert_eq!(c.joints[0].kind, JointKind::Rotational);
        assert_eq!(bodies(&editor), original);
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), before.digest());
        assert!(editor.session.as_mut().unwrap().redo().unwrap());
        editor.refresh().unwrap();
        editor.save().unwrap();
        drop(editor);
        let mut reopened = Editor::testing(DocumentSession::open(path).unwrap());
        assert_eq!(bodies(&reopened), original);
        assert_eq!(
            reopened.graph.as_ref().unwrap().assembly_groups(&[]).len(),
            1
        );
        let undo_links = c
            .joints
            .iter()
            .filter(|j| j.kind == JointKind::Fixed)
            .map(|j| Edit::Remove(j.id.clone()))
            .collect::<Vec<_>>();
        reopened.apply(&undo_links).unwrap();
        assert_eq!(
            reopened.graph.as_ref().unwrap().assembly_groups(&[]).len(),
            3
        );
        assert_eq!(bodies(&reopened), original);
    }
}
