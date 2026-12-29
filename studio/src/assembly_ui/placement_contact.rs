//! Select a physical parent and save it in the same transaction as the placed group.
mod step;

use super::{Named, attachment_endpoint_name, body_endpoint};
use crate::{
    app::Editor,
    assembly::{Address, Graph},
    assets::Prepared,
    construction::cad_task,
    preparation::Job,
    source::{Attachment, AttachmentMethod, Collider, Edit, Endpoint},
    ui::{icons::Icon, theme, widgets},
};
use bevy::math::DVec3;
use bevy_egui::egui;
use phoxal::model::identity::{InstanceId, SourceDigest};
use phoxal_geometry::contact;
use std::collections::BTreeSet;
use std::path::PathBuf;

pub(crate) struct Bodies {
    scope: Vec<InstanceId>,
    moving: BTreeSet<Address>,
    connected: BTreeSet<Address>,
}

impl Bodies {
    pub(crate) fn new(editor: &Editor, moving: &BTreeSet<Address>) -> Option<Self> {
        let document = editor.document()?;
        if !document.kind().is_assembly() || document.definition().children().is_empty() {
            return None;
        }
        let graph = editor.graph.as_ref()?;
        let scope = &editor.occurrence;
        let primary = graph.primary(scope).ok()?.body;
        let mut groups = graph.assembly_groups(scope);
        let connected = groups.swap_remove(groups.iter().position(|g| g.contains(&primary))?);
        // A single attachment must connect the entire selected group to the primary body.
        groups.iter().any(|group| group == moving).then(|| Self {
            scope: scope.clone(),
            moving: moving.clone(),
            connected,
        })
    }

    pub(crate) fn contact(
        &self,
        graph: &Graph,
        assets: &Prepared,
    ) -> Result<(&Address, &Address, AttachmentMethod), &'static str> {
        let mut contact = None;
        for (parent, fixed) in &graph.bodies {
            if !parent.scope.starts_with(&self.scope) || self.moving.contains(parent) {
                continue;
            }
            for moving in &self.moving {
                if let Some(method) = attachment_method(fixed, &graph.bodies[moving], assets) {
                    if contact.is_some() {
                        return Err(
                            "More than one body pair is in contact. Choose the attachment bodies.",
                        );
                    }
                    contact = Some((parent, moving, method));
                }
            }
        }
        let (parent, moving, method) = contact.ok_or(
            "No clear face contact or shaft fit was found. Choose a parent to keep this placement.",
        )?;
        let parent = self
            .connected
            .get(parent)
            .ok_or("The contact has no path to the primary body. Choose a connected parent.")?;
        Ok((parent, moving, method))
    }

    pub(crate) fn seating_offset(&self, graph: &Graph, limit: f64) -> Option<DVec3> {
        let mut correction = None;
        for (parent, fixed) in &graph.bodies {
            if !parent.scope.starts_with(&self.scope) || self.moving.contains(parent) {
                continue;
            }
            for moving in &self.moving {
                for offset in phoxal_geometry::contact::planar_seating_offsets(
                    fixed,
                    &graph.bodies[moving],
                    limit,
                ) {
                    if !self.connected.contains(parent) || correction.replace(offset).is_some() {
                        return None;
                    }
                }
            }
        }
        correction.filter(|offset| offset.length_squared() > 1e-18)
    }
}

fn attachment_method(
    a: &crate::assembly::Body,
    b: &crate::assembly::Body,
    assets: &Prepared,
) -> Option<AttachmentMethod> {
    for (shaft, bore) in [(a, b), (b, a)] {
        if bore.solid.collider == Collider::Compound
            && let Some(asset) = crate::assets::key(&bore.source, &bore.solid.geometry)
                .and_then(|key| assets.get(&key))
            && contact::shaft_fits_bore(shaft, bore, asset)
        {
            return Some(AttachmentMethod::ShaftBore);
        }
    }
    contact::planar_contact(a, b).then_some(AttachmentMethod::Contact)
}

pub(super) struct Draft {
    source: PathBuf,
    revision: SourceDigest,
    scope: Vec<InstanceId>,
    edits: Vec<Edit>,
    pub(super) graph: Graph,
    pub(super) reason: &'static str,
    pub(super) parents: Vec<(String, Endpoint)>,
    pub(super) children: Vec<(String, Endpoint)>,
    inspection: Option<Job<step::Fit>>,
    connected: BTreeSet<Address>,
    fallback: Option<(Endpoint, Endpoint, AttachmentMethod)>,
    picking: Option<BodyRole>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum BodyRole {
    Parent,
    Attached,
}

impl Draft {
    pub(super) fn checking_fasteners(&self) -> bool {
        self.inspection.is_some()
    }

    pub(super) fn commit(
        &self,
        editor: &mut Editor,
        a: Endpoint,
        b: Endpoint,
        method: AttachmentMethod,
    ) -> Result<(), String> {
        if editor.active.as_ref() != Some(&self.source)
            || editor.occurrence != self.scope
            || editor.authoring_digest()? != self.revision
        {
            return Err("Source or geometry changed. Cancel and start the placement again.".into());
        }
        let attachment =
            rigid_offset(&self.graph, &editor.assets.ready, &self.scope, a, b, method)?;
        let mut edits = self.edits.clone();
        edits.push(Edit::AddAttachment(attachment));
        editor.apply(&edits)
    }
}

pub(crate) fn placed_offset(
    graph: &Graph,
    assets: &Prepared,
    scope: &[InstanceId],
    child: &InstanceId,
) -> Result<Option<Attachment>, String> {
    placement_pair(graph, scope, child)
        .map(|(a, b)| rigid_offset(graph, assets, scope, a, b, AttachmentMethod::Placement))
        .transpose()
}

fn rigid_offset(
    graph: &Graph,
    assets: &Prepared,
    scope: &[InstanceId],
    a: Endpoint,
    b: Endpoint,
    method: AttachmentMethod,
) -> Result<Attachment, String> {
    let (frame_a, frame_b) = super::rigid_frames_at_current_pose(graph, scope, &a, &b)?;
    let mut attachment = Attachment {
        id: crate::construction::id("attachment"),
        a,
        b,
        frame_a,
        frame_b,
        collide: false,
        method,
        geometry_a: None,
        geometry_b: None,
    };
    crate::assets::acknowledge_attachment(graph, assets, scope, &mut attachment)?;
    Ok(attachment)
}

/// The first occurrence supplies the assembly primary. Place subsequent mechanisms
/// by their own primary body, leaving every internal joint free.
pub(super) fn placement_pair(
    graph: &Graph,
    scope: &[InstanceId],
    child: &InstanceId,
) -> Option<(Endpoint, Endpoint)> {
    let owner = graph.assembly(scope)?;
    let parent = if owner.primary.is_some() {
        graph.primary(scope).ok()?
    } else {
        // Systems can have a connected chassis without an authored primary.
        // Infer only a unique physical root. Never pick an arbitrary motor.
        let mut roots = owner
            .integration
            .children
            .iter()
            .filter(|part| {
                &part.id != child
                    && !owner
                        .integration
                        .attachments
                        .iter()
                        .any(|a| a.b.child() == Some(&part.id))
            })
            .filter_map(|part| {
                let path = crate::assembly::child_scope(scope, &part.id);
                graph
                    .bodies
                    .keys()
                    .any(|b| b.scope.starts_with(&path))
                    .then_some(path)
            });
        let root = roots.next()?;
        if roots.next().is_some() {
            return None;
        }
        graph.primary(&root).ok()?
    };
    let parent = body_endpoint(scope, &parent.body)?;
    if parent.child()? == child {
        return None;
    }
    let moving = graph
        .primary(&crate::assembly::child_scope(scope, child))
        .ok()?;
    Some((parent, body_endpoint(scope, &moving.body)?))
}

pub(crate) fn task_active(editor: &Editor) -> bool {
    crate::workbench::activity::design_active(editor) && super::selecting_placement_parent(editor)
}

pub(crate) fn viewport_input(editor: &mut Editor, response: &egui::Response, allowed: bool) {
    let Some(form) = editor.assembly.named.as_ref() else {
        return;
    };
    let Some(draft) = &form.placement else { return };
    let Some(role) = draft.picking.filter(|_| !draft.checking_fasteners()) else {
        return;
    };
    if !allowed || response.dragged() || response.ctx.input(|input| input.modifiers.alt) {
        return;
    }
    let pointer = response.hover_pos().or(response.interact_pointer_pos());
    let endpoint = pointer
        .and_then(|point| crate::viewport::surface(editor, point))
        .and_then(|hit| body_endpoint(&editor.occurrence, &hit.body));
    let choices = match role {
        BodyRole::Parent => &draft.parents,
        BodyRole::Attached => &draft.children,
    };
    let candidate = endpoint
        .as_ref()
        .and_then(|endpoint| choices.iter().position(|(_, choice)| choice == endpoint));
    if candidate.is_some() {
        response.ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if response.clicked() {
        let form = editor
            .assembly
            .named
            .as_mut()
            .expect("active placement review");
        if let Some(index) = candidate {
            choose_body(form, role, index);
        } else if endpoint.is_some() {
            form.error = Some(
                match role {
                    BodyRole::Parent => "Choose a parent connected to the primary body.",
                    BodyRole::Attached => "Choose a body in the moving group.",
                }
                .into(),
            );
        }
    }
}

fn choose_body(form: &mut Named, role: BodyRole, index: usize) {
    let draft = form.placement.as_mut().expect("active placement review");
    match role {
        BodyRole::Parent => form.a = index,
        BodyRole::Attached => form.b = index,
    }
    draft.picking = if draft.parents.get(form.a).is_none() {
        Some(BodyRole::Parent)
    } else if draft.children.get(form.b).is_none() {
        Some(BodyRole::Attached)
    } else {
        None
    };
    form.error = None;
}

pub(super) fn body_picker(
    ui: &mut egui::Ui,
    role: BodyRole,
    choices: &[(String, Endpoint)],
    index: usize,
    picking: Option<BodyRole>,
) -> (bool, Option<usize>) {
    let (label, placeholder, menu) = match role {
        BodyRole::Parent => ("Parent body", "Select parent", "Choose parent from list"),
        BodyRole::Attached => (
            "Attached body",
            "Select attached body",
            "Choose attached body from list",
        ),
    };
    reference_picker(
        ui,
        [label, placeholder, menu],
        Icon::Solid,
        choices,
        index,
        picking == Some(role),
    )
}

pub(super) fn reference_picker<T>(
    ui: &mut egui::Ui,
    [label, placeholder, menu]: [&str; 3],
    icon: Icon,
    choices: &[(String, T)],
    index: usize,
    picking: bool,
) -> (bool, Option<usize>) {
    let name = choices.get(index).map_or(placeholder, |(name, _)| name);
    ui.label(label);
    ui.push_id(label, |ui| {
        ui.horizontal(|ui| {
            let reserve = widgets::button::TOOLBAR_ICON_SIZE + ui.spacing().item_spacing.x;
            let width = (ui.available_width() - reserve)
                .min(widgets::button::icon_action_size(ui, name).x)
                .max(1.);
            let pick = ui
                .allocate_ui_with_layout(
                    egui::vec2(width, widgets::button::TOOLBAR_ICON_SIZE),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| cad_task::selection_button(ui, name, !choices.is_empty(), picking),
                )
                .inner;
            let list = widgets::button::toolbar_icon(
                ui,
                Icon::More,
                menu,
                menu,
                None,
                !choices.is_empty(),
            );
            let mut selected = None;
            widgets::submenu::popup_above(&list, |ui| {
                for (choice, (name, _)) in choices.iter().enumerate() {
                    if widgets::submenu::choice(ui, icon, name, choice == index, "") {
                        selected = Some(choice);
                        ui.close();
                    }
                }
            });
            (pick, selected)
        })
        .inner
    })
    .inner
}

pub(crate) fn task(root: &mut egui::Ui, editor: &mut Editor) {
    let mut form = editor
        .assembly
        .named
        .take()
        .expect("active placement review");
    let draft = form.placement.as_ref().expect("active placement draft");
    let checking = draft.checking_fasteners();
    let mut pick = None;
    let mut choice = None;
    let actions = cad_task::panel(
        root,
        "Place & Attach",
        cad_task::Context::None,
        "Attach",
        |ui| {
            cad_task::body(ui, |ui| {
                if checking {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Checking STEP fastener fit…");
                    });
                    return;
                }
                if let Some(error) = &form.error {
                    ui.colored_label(theme::WARNING.color(), error);
                } else if draft.parents.get(form.a).is_none() && !draft.reason.is_empty() {
                    ui.weak(draft.reason);
                }
                for (role, choices, index) in [
                    (BodyRole::Parent, &draft.parents, form.a),
                    (BodyRole::Attached, &draft.children, form.b),
                ] {
                    let (picking, selected) = body_picker(ui, role, choices, index, draft.picking);
                    if picking {
                        pick = Some(role);
                    }
                    if let Some(index) = selected {
                        choice = Some((role, index));
                    }
                }
            });
            cad_task::actions(
                ui,
                "Place and attach",
                !checking
                    && draft.picking.is_none()
                    && draft.parents.get(form.a).is_some()
                    && draft.children.get(form.b).is_some(),
            )
        },
    );
    if actions.cancel
        || !egui::Popup::is_any_open(root.ctx())
            && root.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        editor.revision = editor.revision.wrapping_add(1);
        return;
    }
    if let Some((role, index)) = choice {
        choose_body(&mut form, role, index);
    } else if let Some(role) = pick {
        let draft = form.placement.as_mut().unwrap();
        draft.picking = Some(role).filter(|role| Some(*role) != draft.picking);
        form.error = None;
    } else if actions.accept {
        let parent = draft.parents[form.a].1.clone();
        let child = draft.children[form.b].1.clone();
        match draft.commit(editor, parent, child, AttachmentMethod::Explicit) {
            Ok(()) => {
                editor.revision = editor.revision.wrapping_add(1);
                return;
            }
            Err(error) => form.error = Some(error),
        }
    }
    editor.assembly.named = Some(form);
}

pub(crate) fn place(
    editor: &mut Editor,
    bodies: &Bodies,
    graph: Graph,
    edits: Vec<Edit>,
) -> Result<(), String> {
    let choices = |addresses: &BTreeSet<Address>| {
        addresses
            .iter()
            .filter_map(|address| {
                let endpoint = body_endpoint(&editor.occurrence, address)?;
                Some((attachment_endpoint_name(editor, &endpoint), endpoint))
            })
            .collect::<Vec<_>>()
    };
    let contact = bodies
        .contact(&graph, &editor.assets.ready)
        .map(|(parent, moving, method)| {
            (
                body_endpoint(&editor.occurrence, parent).unwrap(),
                body_endpoint(&editor.occurrence, moving).unwrap(),
                method,
            )
        });
    let mut draft = Draft {
        source: editor.active.clone().ok_or("The authoring source closed")?,
        revision: editor.authoring_digest()?,
        scope: editor.occurrence.clone(),
        edits,
        graph,
        reason: contact.as_ref().err().copied().unwrap_or_default(),
        parents: choices(&bodies.connected),
        children: choices(&bodies.moving),
        connected: bodies.connected.clone(),
        inspection: None,
        fallback: contact.ok(),
        picking: Some(BodyRole::Parent),
    };
    match step::start(bodies, &draft.graph, &editor.assets.ready) {
        Ok(None) => {
            if let Some((parent, moving, method)) = draft.fallback.take() {
                return draft.commit(editor, parent, moving, method);
            }
        }
        Ok(Some(job)) => draft.inspection = Some(job),
        Err(error) => draft.reason = error.message(),
    }
    editor.assembly.named = Some(Named {
        a: usize::MAX,
        b: if draft.children.len() == 1 {
            0
        } else {
            usize::MAX
        },
        placement: Some(draft),
        mounts: None,
        error: None,
    });
    editor.revision = editor.revision.wrapping_add(1);
    Ok(())
}

pub(super) fn poll(editor: &mut Editor) {
    let Some(result) = editor
        .assembly
        .named
        .as_mut()
        .and_then(|form| form.placement.as_mut())
        .and_then(|draft| draft.inspection.as_mut())
        .and_then(Job::poll)
    else {
        return;
    };
    let mut form = editor.assembly.named.take().unwrap();
    let draft = form.placement.as_mut().unwrap();
    draft.inspection = None;
    let result = result.unwrap_or(Err(step::FitError::Unavailable));
    let attachment = match result {
        Ok(Some((parent, child))) if draft.connected.contains(&parent) => {
            let endpoints =
                body_endpoint(&draft.scope, &parent).zip(body_endpoint(&draft.scope, &child));
            if draft.fallback.as_ref().is_some_and(|(a, b, _)| {
                endpoints
                    .as_ref()
                    .is_some_and(|(parent, child)| a != parent || b != child)
            }) {
                draft.reason = "The fasteners and surface contact identify different bodies. Choose the attachment bodies.";
                None
            } else {
                endpoints.map(|(parent, child)| (parent, child, AttachmentMethod::Fastener))
            }
        }
        Ok(Some(_)) => {
            draft.reason =
                "The fastened body has no path to the primary body. Choose a connected parent.";
            None
        }
        Ok(None) => draft.fallback.take(),
        Err(error) => {
            draft.reason = error.message();
            None
        }
    };
    if let Some((parent, child, method)) = attachment {
        match draft.commit(editor, parent, child, method) {
            Ok(()) => {
                editor.revision = editor.revision.wrapping_add(1);
                return;
            }
            Err(error) => form.error = Some(error),
        }
    }
    if draft.reason.is_empty() {
        draft.reason = "Review this placement and choose the attachment bodies.";
    }
    editor.assembly.named = Some(form);
    editor.revision = editor.revision.wrapping_add(1);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assembly_ui::cancel;
    use crate::documents::DocumentSession;
    use crate::source::Pose;
    use bevy::math::DQuat;
    use phoxal::model::identity::{DefinitionUid, ObjectId};

    fn address(name: &str) -> Address {
        Address {
            scope: vec![name.parse().unwrap()],
            object: name.parse().unwrap(),
        }
    }

    fn component(package: &std::path::Path, name: &str, uid: u8, geometry: &str) {
        let uid = DefinitionUid::from_bytes([uid; 16]).unwrap();
        std::fs::write(
            package.join(format!("{name}.xml")),
            format!(r#"<component schema="1" uid="{uid}" name="{name}"><solid id="{name}" {geometry}/><primary body="{name}"/></component>"#),
        ).unwrap();
    }

    fn editor(clamp: bool) -> (tempfile::TempDir, Editor) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("system.xml");
        std::fs::write(dir.path().join("motor.xml"), r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Motor"><solid id="housing" geometry="cylinder" radius="0.04" length="0.1"/><primary body="housing"/></component>"#).unwrap();
        let box_geometry = r#"geometry="box" size="0.2 0.2 0.02""#;
        component(dir.path(), "chassis", 228, box_geometry);
        let secondary = if clamp {
            component(dir.path(), "clamp", 229, box_geometry);
            r#"<include id="clamp" ownership="owned" path="clamp.xml" position="0 0 0.12"/>
<attachment id="clamp-base" a="chassis.solid:chassis" b="clamp.solid:clamp" frame_a="0 0 0.12"/>"#
        } else {
            ""
        };
        std::fs::write(
            &path,
            format!(
                r#"<system schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi" name="Assembly">
<include id="chassis" ownership="owned" path="chassis.xml"/>
<primary child="chassis"/>
<include id="motor" ownership="owned" path="motor.xml" position="0 0 0.20"/>
{secondary}
</system>"#
            ),
        )
        .unwrap();
        let editor = Editor::testing(DocumentSession::open(path).unwrap());
        (dir, editor)
    }

    fn motor() -> Address {
        Address {
            scope: vec![InstanceId::new("motor").unwrap()],
            object: ObjectId::new("housing").unwrap(),
        }
    }

    fn placement(editor: &mut Editor, position: [f64; 3], rotation: DQuat) {
        let edits = vec![Edit::SetPose {
            id: ObjectId::new("motor").unwrap(),
            pose: Pose {
                position,
                rotation: rotation.to_array(),
            },
        }];
        let preview = crate::mechanism_edit::preview_graph(editor, &edits).unwrap();
        let groups = Bodies::new(editor, &BTreeSet::from([motor()])).unwrap();
        place(editor, &groups, preview, edits).unwrap();
    }

    #[test]
    fn cylinder_end_on_chassis_saves_exact_nested_body_and_pose_in_one_undo() {
        let (dir, mut editor) = editor(false);
        let before = editor.document().unwrap().digest();
        let motor_source = std::fs::read(dir.path().join("motor.xml")).unwrap();
        placement(&mut editor, [0., 0., 0.06], DQuat::from_rotation_z(0.27));
        let doc = editor.document().unwrap();
        let attachment = &doc.definition().integration().unwrap().attachments[0];
        assert_eq!(
            attachment.a,
            body_endpoint(&[], &address("chassis")).unwrap()
        );
        assert_eq!(attachment.b, body_endpoint(&[], &motor()).unwrap());
        assert_eq!(attachment.method, AttachmentMethod::Contact);
        assert!(doc.source().contains("method=\"contact\""));
        assert!(editor.assembly.named.is_none());
        let graph = editor.graph.as_ref().unwrap();
        assert_eq!(graph.bodies[&motor()].pose.position, [0., 0., 0.06]);
        assert!(graph.disconnected.is_empty(), "{:?}", graph.issues);
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), before);
        assert!(!editor.session.as_mut().unwrap().undo().unwrap());
        assert_eq!(
            std::fs::read(dir.path().join("motor.xml")).unwrap(),
            motor_source
        );
    }

    #[test]
    fn no_clear_contact_keeps_draft_inert_until_parent_choice() {
        for (position, rotation) in [
            ([0., 0., 0.065], DQuat::IDENTITY),  // visible gap
            ([0.14, 0., 0.06], DQuat::IDENTITY), // tangent disk and plate edge
            ([0., 0., 0.055], DQuat::IDENTITY),  // interference
            (
                [0., 0., 0.05],
                DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2),
            ), // curved contact
        ] {
            let (_dir, mut editor) = editor(false);
            let before = editor.document().unwrap().digest();
            placement(&mut editor, position, rotation);
            let form = editor.assembly.named.as_ref().unwrap();
            assert_eq!(form.a, usize::MAX);
            let draft = form.placement.as_ref().unwrap();
            assert!(draft.reason.contains("No clear face contact"));
            assert_eq!(draft.graph.bodies[&motor()].pose.position, position);
            assert_eq!(editor.document().unwrap().digest(), before);
            assert!(cancel(&mut editor));
            assert_eq!(editor.document().unwrap().digest(), before);
            placement(&mut editor, position, rotation);
            let draft = editor.assembly.named.take().unwrap().placement.unwrap();
            draft
                .commit(
                    &mut editor,
                    draft.parents[0].1.clone(),
                    draft.children[0].1.clone(),
                    AttachmentMethod::Explicit,
                )
                .unwrap();
            let doc = editor.document().unwrap();
            assert_eq!(
                doc.definition().integration().unwrap().attachments[0].method,
                AttachmentMethod::Explicit
            );
            assert_eq!(
                editor.graph.as_ref().unwrap().bodies[&motor()]
                    .pose
                    .position,
                position
            );
        }
    }

    #[test]
    fn a_wheel_bore_attaches_to_the_nested_shaft_and_keeps_the_motor_joint() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("system.xml");
        std::fs::write(dir.path().join("motor.xml"), r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Motor">
<solid id="housing" label="Housing" geometry="cylinder" radius="0.019" length="0.045"/>
<solid id="shaft" label="Output shaft" geometry="cylinder" radius="0.006" length="0.017" position="0 0 0.031"/>
<joint id="shaft_joint" kind="rotational" a="housing" b="shaft" frame_a="0 0 0.031" axis="0 0 1"/>
<primary body="housing"/></component>"#).unwrap();
        std::fs::write(
            dir.path().join("wheel.glb"),
            crate::run::glb_fixture::wheel_glb(0.00612),
        )
        .unwrap();
        component(
            dir.path(),
            "wheel",
            228,
            r#"geometry="glb" asset="wheel.glb" scale="1" up="+Z" forward="+X" collider="compound""#,
        );
        std::fs::write(
            &path,
            r#"<system schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi" name="Wheel Mount">
<include id="motor" ownership="owned" path="motor.xml"/>
<primary child="motor"/>
<include id="wheel" ownership="owned" path="wheel.xml" position="0 0 0.065"/>
</system>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(DocumentSession::open(path).unwrap());
        let requests = crate::assets::requests(editor.resolved.as_ref().unwrap());
        let (assets, errors) =
            crate::assets::prepare(requests, &std::sync::atomic::AtomicBool::new(false)).unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        editor.assets.ready = assets;
        let original = editor.document().unwrap().digest();
        let wheel = address("wheel");
        let bodies = Bodies::new(&editor, &BTreeSet::from([wheel.clone()])).unwrap();
        let edits = vec![Edit::SetPose {
            id: wheel.object.clone(),
            pose: Pose {
                position: [0., 0., 0.031],
                ..Default::default()
            },
        }];
        let candidate = crate::mechanism_edit::preview_graph(&editor, &edits).unwrap();
        place(&mut editor, &bodies, candidate, edits).unwrap();
        let doc = editor.document().unwrap();
        let attachment = &doc.definition().integration().unwrap().attachments[0];
        assert_eq!(attachment.method, AttachmentMethod::ShaftBore);
        assert_eq!(
            attachment.a,
            Endpoint::Body {
                path: vec![InstanceId::new("motor").unwrap()],
                solid: ObjectId::new("shaft").unwrap()
            }
        );
        assert_eq!(attachment.b, body_endpoint(&[], &wheel).unwrap());
        assert!(attachment.geometry_b.is_some());
        assert!(doc.source().contains("method=\"shaft_bore\""));
        let graph = editor.graph.as_ref().unwrap();
        assert!(graph.issues.is_empty(), "{:?}", graph.issues);
        assert_eq!(
            graph
                .constraints
                .iter()
                .filter(|link| link.joint.is_some())
                .count(),
            1
        );
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), original);
    }

    #[test]
    fn equal_contacts_require_a_parent_selection() {
        let (_dir, mut editor) = editor(true);
        placement(&mut editor, [0., 0., 0.06], DQuat::IDENTITY);
        let draft = editor
            .assembly
            .named
            .as_ref()
            .unwrap()
            .placement
            .as_ref()
            .unwrap();
        assert!(draft.reason.contains("More than one body pair"));
        assert_eq!(draft.parents.len(), 2);
        assert!(
            Bodies::new(
                &editor,
                &BTreeSet::from([address("chassis"), address("clamp")])
            )
            .is_none()
        );
    }

    #[test]
    #[ignore = "requires the Open Cascade STEP importer and fixture generator"]
    fn step_placement_commits_a_unique_fastener_pair_and_defers_uncertain_pairs() {
        use std::{
            fmt::Write as _,
            process::{Command, Stdio},
            sync::atomic::AtomicBool,
            time::{Duration, Instant},
        };

        let fixtures = tempfile::tempdir().unwrap();
        let generator = std::env::var_os("PHOXAL_STEP_FIXTURES").unwrap();
        assert!(
            Command::new(generator)
                .arg(fixtures.path())
                .stdout(Stdio::null())
                .status()
                .unwrap()
                .success()
        );
        for (camera, bracket, extras, manual_reason) in [
            ("camera", "bracket", &["left", "right"][..], None),
            ("camera-with-screws", "bracket", &[][..], None),
            ("camera", "bracket-with-screws", &[][..], None),
            (
                "camera",
                "bracket",
                &["left"][..],
                Some("One seated STEP fastener"),
            ),
            (
                "camera-with-raised-screw",
                "bracket",
                &[][..],
                Some("One seated STEP fastener"),
            ),
            (
                "camera",
                "bracket",
                &["left", "right", "competing"][..],
                Some("more than one body pair"),
            ),
        ] {
            let package = tempfile::tempdir().unwrap();
            let mut xml =
                r#"<system schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi" name="Camera mount">"#
                    .to_owned();
            let parts = [("camera", camera), ("bracket", bracket)]
                .into_iter()
                .chain(
                    extras
                        .iter()
                        .copied()
                        .map(|part| (part, if part == "competing" { "bracket" } else { part })),
                );
            for (index, (part, model)) in parts.enumerate() {
                let pose = if part == "camera" {
                    "0 0 0.001"
                } else {
                    "0 0 0"
                };
                std::fs::copy(
                    fixtures.path().join(format!("{model}.step")),
                    package.path().join(format!("{part}.step")),
                )
                .unwrap();
                component(
                    package.path(),
                    part,
                    229 + index as u8,
                    &format!(r#"geometry="step" asset="{part}.step""#),
                );
                writeln!(
                    xml,
                    r#"<include id="{part}" ownership="owned" path="{part}.xml" position="{pose}"/>"#
                )
                .unwrap();
                if part != "bracket" && part != "camera" {
                    writeln!(
                        xml,
                        r#"<attachment id="seat-{part}" a="bracket.solid:bracket" b="{part}.solid:{part}"/>"#
                    )
                    .unwrap();
                }
            }
            xml.push_str(r#"<primary child="bracket"/></system>"#);
            let path = package.path().join("system.xml");
            std::fs::write(&path, xml).unwrap();
            let mut editor = Editor::testing(DocumentSession::open(path).unwrap());
            let requests = crate::assets::requests(editor.resolved.as_ref().unwrap());
            let (assets, errors) =
                crate::assets::prepare(requests, &AtomicBool::new(false)).unwrap();
            assert!(errors.is_empty(), "{errors:?}");
            editor.assets.ready = assets;
            let before = editor.document().unwrap().digest();
            let groups = Bodies::new(&editor, &BTreeSet::from([address("camera")])).unwrap();
            let edits = vec![Edit::SetPose {
                id: address("camera").object,
                pose: Pose::default(),
            }];
            let staged = crate::mechanism_edit::preview_graph(&editor, &edits).unwrap();
            place(&mut editor, &groups, staged, edits).unwrap();
            assert_eq!(editor.document().unwrap().digest(), before);
            let deadline = Instant::now() + Duration::from_secs(10);
            while editor
                .assembly
                .named
                .as_ref()
                .and_then(|form| form.placement.as_ref())
                .is_some_and(Draft::checking_fasteners)
            {
                assert!(Instant::now() < deadline, "STEP inspection did not settle");
                poll(&mut editor);
                std::thread::sleep(Duration::from_millis(5));
            }
            if let Some(reason) = manual_reason {
                let draft = editor
                    .assembly
                    .named
                    .as_ref()
                    .unwrap()
                    .placement
                    .as_ref()
                    .unwrap();
                assert!(draft.reason.contains(reason), "{}", draft.reason);
                assert_eq!(editor.document().unwrap().digest(), before);
                assert!(cancel(&mut editor));
                continue;
            }
            assert!(editor.assembly.named.is_none());
            let doc = editor.document().unwrap();
            assert!(doc.source().contains("method=\"fastener\""));
            let integration = doc.definition().integration().unwrap();
            assert_eq!(integration.attachments.len(), extras.len() + 1);
            assert_eq!(
                editor.graph.as_ref().unwrap().bodies.len(),
                extras.len() + 2
            );
            let attachment = integration.attachments.last().unwrap();
            assert_eq!(
                attachment.a,
                body_endpoint(&[], &address("bracket")).unwrap()
            );
            assert_eq!(
                attachment.b,
                body_endpoint(&[], &address("camera")).unwrap()
            );
            assert!(attachment.geometry_a.is_some() && attachment.geometry_b.is_some());
            assert_eq!(attachment.method, AttachmentMethod::Fastener);
            assert_eq!(
                editor.graph.as_ref().unwrap().bodies[&address("camera")].pose,
                Pose::default()
            );
            assert!(editor.session.as_mut().unwrap().undo().unwrap());
            editor.refresh().unwrap();
            assert_eq!(editor.document().unwrap().digest(), before);
        }
    }
}
