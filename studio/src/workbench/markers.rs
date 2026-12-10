//! Screen-sized physical references, projected from authored or captured frames.
//! Badges identify capabilities; their leaders always end at the actual model frame.
use super::*;
use crate::{
    assembly::Address,
    run_ui::Selection,
    source::{JointKind, Pose},
};
use bevy::math::{DQuat, DVec3};
#[cfg(test)]
mod qualification;

#[derive(Clone)]
struct Marker {
    address: Address,
    selection: Selection,
    owner: ObjectId,
    pose: Pose,
    icon: Icon,
    kind: &'static str,
    name: String,
    located: bool,
    joint: Option<(JointKind, [f64; 3], Pose)>,
    endpoints: Option<[String; 2]>,
}

impl Marker {
    fn label(&self) -> String {
        format!("{} · {}", self.name, self.kind)
    }

    fn connections(&self) -> Option<String> {
        let [first, second] = self.endpoints.as_ref()?;
        Some(format!("{first} ↔ {second}"))
    }
}
fn graph(editor: &Editor) -> Option<&crate::assembly::Graph> {
    if crate::viewport::runtime(editor) {
        editor.displayed_run().prepared.as_ref().map(|p| &p.graph)
    } else {
        spatial::preview_graph(editor)
            .or(editor.construction.graph.as_ref())
            .or(editor.mechanism.graph.as_ref())
            .or(crate::assembly_ui::placement_graph(editor))
            .or(editor.graph.as_ref())
    }
}
fn display_name(editor: &Editor, address: &Address) -> String {
    if !crate::viewport::runtime(editor)
        && address.scope == editor.occurrence
        && let Some(doc) = editor.document()
    {
        return ui::object_summary::label(&doc, &address.object);
    }
    let root = if crate::viewport::runtime(editor) {
        editor.displayed_run().prepared.as_ref().map(|p| &p.root)
    } else {
        editor.resolved.as_ref()
    };
    root.and_then(|root| {
        root.occurrences
            .iter()
            .find(|o| o.path.instances == address.scope)
            .map(|o| {
                let name = ui::object_summary::label(
                    &root.definitions[&o.source].document,
                    &address.object,
                );
                if address.scope.is_empty() {
                    name
                } else {
                    format!(
                        "{} / {name}",
                        graph(editor).map_or("System", |g| g.scope_name(&address.scope))
                    )
                }
            })
    })
    .unwrap_or_else(|| address.object.to_string())
}
fn collect(editor: &Editor) -> Vec<Marker> {
    let Some(graph) = graph(editor) else {
        return Vec::new();
    };
    let bodies = crate::viewport::bodies(editor);
    let by_address = bodies
        .iter()
        .map(|body| (&body.address, body))
        .collect::<std::collections::BTreeMap<_, _>>();
    let mut markers = Vec::new();
    for body in &bodies {
        if !editor.view.capability_frames {
            break;
        }
        let Some(component) = graph.assembly(&body.address.scope) else {
            continue;
        };
        let address = |id: &ObjectId| Address {
            scope: body.address.scope.clone(),
            object: id.clone(),
        };
        let origin = |id: &ObjectId| crate::resources::Origin {
            scope: body.address.scope.clone(),
            capability: id.clone(),
        };
        let mut add = |id: &ObjectId,
                       pose: Pose,
                       kind: &'static str,
                       element: &str,
                       selection: Selection,
                       located| {
            let address = address(id);
            markers.push(Marker {
                name: display_name(editor, &address),
                address,
                selection,
                owner: body.selection.clone(),
                pose: crate::mechanics::compose(body.pose, pose),
                icon: Icon::capability(element),
                kind,
                located,
                joint: None,
                endpoints: None,
            });
        };
        for value in component
            .batteries
            .iter()
            .filter(|v| v.body.as_ref() == Some(&body.address.object))
        {
            add(
                &value.id,
                Pose::default(),
                "Battery",
                "battery",
                Selection::Battery(origin(&value.id)),
                false,
            );
        }
        for value in component
            .computing
            .iter()
            .filter(|v| v.body.as_ref() == Some(&body.address.object))
        {
            add(
                &value.id,
                Pose::default(),
                "Computing",
                "computing",
                Selection::Host(origin(&value.id)),
                false,
            );
        }
        for value in component
            .contact_sensors
            .iter()
            .filter(|v| v.body == body.address.object)
        {
            add(
                &value.id,
                Pose::default(),
                "Contact sensor",
                "contact_sensor",
                Selection::ContactSensor(address(&value.id)),
                false,
            );
        }
        for value in component
            .perception_sensors
            .iter()
            .filter(|v| v.body == body.address.object)
        {
            add(
                &value.id,
                value.pose,
                value.label(),
                "range_sensor",
                Selection::PerceptionSensor(address(&value.id)),
                false,
            );
        }
        for value in component
            .imus
            .iter()
            .filter(|v| v.body == body.address.object)
        {
            add(
                &value.id,
                value.pose,
                "IMU",
                "imu",
                Selection::Imu(address(&value.id)),
                true,
            );
        }
        for value in component
            .lights
            .iter()
            .filter(|v| v.body == body.address.object)
        {
            add(
                &value.id,
                value.pose,
                "Indicator Light",
                "light",
                Selection::Light(address(&value.id)),
                true,
            );
        }
        for value in component
            .vacuums
            .iter()
            .filter(|v| v.body == body.address.object)
        {
            add(
                &value.id,
                value.pose,
                "Vacuum",
                "vacuum",
                Selection::Vacuum(address(&value.id)),
                true,
            );
        }
        for value in component
            .charge_ports
            .iter()
            .filter(|v| v.body == body.address.object)
        {
            add(
                &value.id,
                value.pose,
                "Charging port",
                "charge_port",
                Selection::ChargePort(address(&value.id)),
                true,
            );
        }
    }
    for constraint in &graph.constraints {
        let (Some(a), Some(b)) = (
            by_address.get(&constraint.a).copied(),
            by_address.get(&constraint.b).copied(),
        ) else {
            continue;
        };
        let pose = crate::mechanics::compose(a.pose, constraint.frame_a);
        let frame_b = crate::mechanics::compose(b.pose, constraint.frame_b);
        let name = display_name(editor, &constraint.address);
        if editor.view.joint_markers {
            let (kind, icon) = constraint
                .joint
                .as_ref()
                .map_or(("Attachment", Icon::Connect), |j| {
                    (joint_name(j.kind), Icon::joint(j.kind))
                });
            markers.push(Marker {
                address: constraint.address.clone(),
                selection: Selection::Joint(constraint.address.clone()),
                owner: a.selection.clone(),
                pose,
                icon,
                kind,
                name: name.clone(),
                located: true,
                endpoints: Some([
                    display_name(editor, &constraint.a),
                    display_name(editor, &constraint.b),
                ]),
                joint: Some((
                    constraint
                        .joint
                        .as_ref()
                        .map_or(JointKind::Fixed, |j| j.kind),
                    constraint.joint.as_ref().map_or([0., 0., 1.], |j| j.axis),
                    frame_b,
                )),
            });
        }
        if !editor.view.capability_frames {
            continue;
        }
        if let Some(joint) = &constraint.joint {
            for (present, kind, element, selection) in [
                (
                    joint.actuation.is_some(),
                    "Actuation",
                    "actuation",
                    Selection::Actuation(constraint.address.clone()),
                ),
                (
                    joint.encoder.is_some(),
                    "Encoder",
                    "encoder",
                    Selection::Encoder(constraint.address.clone()),
                ),
                (
                    joint.brake.is_some(),
                    "Brake",
                    "brake",
                    Selection::Brake(constraint.address.clone()),
                ),
            ] {
                if present {
                    markers.push(Marker {
                        address: constraint.address.clone(),
                        selection,
                        owner: a.selection.clone(),
                        pose,
                        icon: Icon::capability(element),
                        kind,
                        name: name.clone(),
                        located: true,
                        joint: None,
                        endpoints: None,
                    });
                }
            }
        }
    }
    markers
}
fn joint_name(kind: JointKind) -> &'static str {
    match kind {
        JointKind::Rotational => "Rotational Joint",
        JointKind::Linear => "Linear Joint",
        JointKind::Fixed => "Fixed Joint",
    }
}
fn selected(editor: &Editor, marker: &Marker) -> bool {
    if crate::viewport::runtime(editor) {
        crate::run_ui::inspector(editor).selection.as_ref() == Some(&marker.selection)
    } else {
        marker.address.scope == editor.occurrence
            && editor.selected() == Some(&marker.address.object)
            && (marker.joint.is_some()
                || !matches!(
                    marker.selection,
                    Selection::Actuation(_) | Selection::Encoder(_) | Selection::Brake(_)
                ))
    }
}
fn line(painter: &egui::Painter, points: [egui::Pos2; 2], color: egui::Color32, width: f32) {
    painter.line_segment(
        points,
        egui::Stroke::new(width + 2.5, theme::CANVAS.color()),
    );
    painter.line_segment(points, egui::Stroke::new(width, color));
}
/// A short orientation reference and a motion symbol replace duplicate XYZ triads and long poles.
pub(crate) fn joint_reference(
    ui: &egui::Ui,
    editor: &Editor,
    pose: Pose,
    reference: (JointKind, [f64; 3], Pose),
    color: egui::Color32,
) {
    let (kind, axis, second) = reference;
    let project = |p| spatial::project(editor, p);
    let pivot = DVec3::from_array(pose.position);
    let Some(center) = project(pivot) else { return };
    let axis = DQuat::from_array(pose.rotation) * DVec3::from_array(axis).normalize_or_zero();
    let camera = editor.view.transform();
    let depth = if editor.view.orthographic {
        editor.view.distance
    } else {
        -(camera.rotation.inverse() * crate::camera::point(pivot.to_array())
            - camera.rotation.inverse() * camera.translation)
            .z
    };
    let scale = f64::from(
        depth.max(editor.view.near_clip()) * crate::camera::VERTICAL_FACTOR
            / editor.canvas.height().max(1.),
    );
    if kind != JointKind::Fixed
        && let (Some(a), Some(b)) = (
            project(pivot - axis * scale * 25.),
            project(pivot + axis * scale * 25.),
        )
    {
        line(ui.painter(), [a, b], color, 1.5);
        let normal = (b - a).normalized().rot90();
        for end in [a, b] {
            line(
                ui.painter(),
                [end - normal * 3., end + normal * 3.],
                color,
                1.5,
            );
        }
    }
    if kind == JointKind::Rotational && axis.length_squared() > 0. {
        let u = axis.any_orthonormal_vector();
        let v = axis.cross(u);
        let points = (0..=40)
            .filter_map(|i| {
                let angle = i as f64 / 40. * std::f64::consts::TAU * 0.84;
                project(pivot + (u * angle.cos() + v * angle.sin()) * scale * 18.)
            })
            .collect::<Vec<_>>();
        for pair in points.windows(2) {
            line(ui.painter(), [pair[0], pair[1]], color, 1.5);
        }
        if points.len() > 1 {
            let end = points[points.len() - 1];
            let direction = (end - points[points.len() - 2]).normalized();
            for side in [-1., 1.] {
                line(
                    ui.painter(),
                    [end, end - direction * 5. + direction.rot90() * 3. * side],
                    color,
                    1.5,
                );
            }
        }
    }
    ui.painter()
        .circle_filled(center, 4., theme::CANVAS.color());
    ui.painter()
        .circle_stroke(center, 4., egui::Stroke::new(1.5, color));
    if let Some(second) = project(DVec3::from_array(second.position))
        && second.distance(center) > 3.
    {
        line(ui.painter(), [center, second], theme::SECONDARY.color(), 1.);
        ui.painter()
            .circle_stroke(second, 3., egui::Stroke::new(1., theme::SECONDARY.color()));
    }
}
fn place(anchor: egui::Pos2, bounds: egui::Rect, reserved: &[egui::Rect]) -> Option<egui::Rect> {
    for column in [
        1., -1., 2., -2., 0., 3., -3., 4., -4., 5., -5., 6., -6., 7., -7., 8., -8., 9., -9., 10.,
        -10., 11., -11., 12., -12.,
    ] {
        for row in [-1., 0., 1., -2., 2., -3., 3., -4., 4., -5., 5.] {
            let center = anchor + egui::vec2(column * 42., row * 36.);
            let rect = egui::Rect::from_center_size(center, egui::vec2(30., 30.));
            if bounds.contains_rect(rect)
                && !reserved
                    .iter()
                    .any(|other| other.expand(4.).intersects(rect))
            {
                return Some(rect);
            }
        }
    }
    None
}
type MarkerId = (
    Vec<phoxal::model::identity::InstanceId>,
    ObjectId,
    &'static str,
);
struct MarkerGroup {
    identity: MarkerId,
    clustered: bool,
    anchor: egui::Pos2,
    members: Vec<(Marker, egui::Pos2)>,
}
fn group(members: Vec<(Marker, egui::Pos2)>) -> MarkerGroup {
    let (marker, anchor) = &members[0];
    MarkerGroup {
        identity: (
            marker.address.scope.clone(),
            marker.address.object.clone(),
            marker.kind,
        ),
        anchor: *anchor,
        clustered: false,
        members,
    }
}
fn clusters(
    editor: &Editor,
    projected: Vec<(Marker, egui::Pos2)>,
    crowded: bool,
) -> Vec<MarkerGroup> {
    if !crowded {
        return projected
            .into_iter()
            .map(|member| group(vec![member]))
            .collect();
    }
    // Build proximity groups in source order, not quantized screen-cell order.
    // Moving across an arbitrary pixel boundary must not reverse placement priority.
    let mut buckets: Vec<Vec<(Marker, egui::Pos2)>> = Vec::new();
    for member in projected {
        if let Some(bucket) = buckets
            .iter_mut()
            .find(|bucket| bucket[0].1.distance_sq(member.1) < 32. * 32.)
        {
            bucket.push(member);
        } else {
            buckets.push(vec![member]);
        }
    }
    let mut result = Vec::new();
    let mut highlights = Vec::new();
    for members in buckets {
        if members.len() > 1 {
            // The cluster keeps its identity, anchor and slot when a member is selected.
            let mut cluster = group(members);
            // Keep the original cluster distinct from an individually selected seed.
            cluster.clustered = true;
            cluster.members.retain(|member| {
                if selected(editor, &member.0) {
                    highlights.push(group(vec![member.clone()]));
                    false
                } else {
                    true
                }
            });
            if !cluster.members.is_empty() {
                result.push(cluster);
            }
        } else {
            // Ordinary icons never reorder to put the selection first.
            result.extend(members.into_iter().map(|member| group(vec![member])));
        }
    }
    // Additional selected references use spare slots after all stable cluster/individual slots.
    result.extend(highlights);
    result
}

/// Returns true while a marker owns the pointer, before canvas gestures are admitted.
pub fn show(ui: &mut egui::Ui, editor: &mut Editor, interactive: bool) -> bool {
    if editor.construction.placing.is_some()
        || crate::construction::connecting(editor)
        || crate::assembly_ui::placing_reference(editor)
        || crate::assembly_ui::picking_surfaces(editor)
        || spatial::connecting(editor)
        || spatial::dragging(editor)
    {
        return false;
    }
    let state = editor.displayed_run();
    if crate::viewport::runtime(editor)
        && !editor.view.joint_markers
        && let Some(address) = crate::run_ui::inspector(editor)
            .selection
            .as_ref()
            .and_then(Selection::joint)
        && let (Some(prepared), Some(observation)) = (&state.prepared, &state.observation)
        && let Some(constraint) = prepared
            .graph
            .constraints
            .iter()
            .find(|c| &c.address == address)
        && let Some((first, second)) = observation.constraint_frames(constraint)
    {
        let (kind, axis) = constraint
            .joint
            .as_ref()
            .map_or((JointKind::Fixed, [0., 0., 1.]), |joint| {
                (joint.kind, joint.axis)
            });
        joint_reference(
            ui,
            editor,
            first,
            (kind, axis, second),
            theme::ACCENT.color(),
        );
    }
    let markers = collect(editor);
    let crowded = markers.len() > 24;
    let bounds = egui::Rect::from_min_max(
        editor.canvas.left_top() + egui::vec2(8., 48.),
        editor.canvas.right_bottom() - egui::vec2(8., 64.),
    );
    // Keep marker slots clear of the fixed orientation control.
    let mut reserved = vec![widgets::orientation::bounds(editor.canvas).expand(8.)];
    let projected = markers
        .into_iter()
        .filter_map(|marker| {
            let anchor = spatial::project(editor, DVec3::from_array(marker.pose.position))
                .filter(|p| editor.canvas.shrink(4.).contains(*p))?;
            Some((marker, anchor))
        })
        .collect::<Vec<_>>();
    let slots_key = ui
        .id()
        .with(("physical-marker-slots", &editor.active, &editor.occurrence));
    let previous = ui.ctx().data_mut(|d| {
        d.get_temp_mut_or_default::<std::collections::BTreeMap<(MarkerId, bool), egui::Vec2>>(
            slots_key,
        )
        .clone()
    });
    let mut slots = std::collections::BTreeMap::new();
    let placed = clusters(editor, projected, crowded)
        .into_iter()
        .filter_map(|group| {
            let anchor = group.anchor;
            let slot_id = (group.identity.clone(), group.clustered);
            // Keep the previous relative slot while it remains usable.
            // Two points of clearance hysteresis prevent tiny camera changes from repacking neighbors.
            let preferred = previous
                .get(&slot_id)
                .map(|offset| egui::Rect::from_center_size(anchor + *offset, egui::vec2(30., 30.)));
            let rect = preferred
                .filter(|rect| {
                    bounds.contains_rect(*rect)
                        && !reserved
                            .iter()
                            .any(|other| other.expand(2.).intersects(*rect))
                })
                .or_else(|| place(anchor, bounds, &reserved))?;
            reserved.push(rect);
            slots.insert(slot_id, rect.center() - anchor);
            Some((group, anchor, rect))
        })
        .collect::<Vec<_>>();
    ui.ctx().data_mut(|d| d.insert_temp(slots_key, slots));
    let mut owns = false;
    let mut activate = None;
    let mut badges = Vec::new();
    let mut captions = Vec::new();
    for (cluster, anchor, rect) in placed {
        let members = cluster.members;
        let group = members.len() > 1;
        let marker = &members[0].0;
        let selected = selected(editor, marker);
        // A pointer over a different surface must not remove this marker's
        // click sense for the next frame, when the pointer can be over the marker.
        let response = ui.interact(
            rect,
            ui.id()
                .with(("physical-marker", &cluster.identity, cluster.clustered)),
            if interactive || group {
                egui::Sense::click()
            } else {
                egui::Sense::hover()
            },
        );
        let label = if group {
            format!("{} references", members.len())
        } else {
            marker.label()
        };
        response.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::Button,
                interactive || group,
                selected,
                format!("Viewport {label}"),
            )
        });
        let response = if interactive || group {
            response.on_hover_cursor(egui::CursorIcon::PointingHand)
        } else {
            response
        };
        let highlighted = selected || response.hovered() || response.has_focus();
        let color = if highlighted {
            theme::ACCENT.color()
        } else {
            theme::SECONDARY.color()
        };
        if highlighted
            && !group
            && let Some(reference) = marker.joint
        {
            joint_reference(ui, editor, marker.pose, reference, color);
        }
        let center = rect.center();
        let corner = egui::pos2(center.x, anchor.y);
        for points in [[anchor, corner], [corner, center]] {
            line(
                ui.painter(),
                points,
                if highlighted {
                    theme::ACCENT.color()
                } else {
                    theme::BORDER.color()
                },
                1.,
            );
        }
        ui.painter().circle_filled(anchor, 2.5, color);
        badges.push((
            rect,
            selected,
            color,
            highlighted,
            if group { Icon::Duplicate } else { marker.icon },
            if group { members.len() } else { 0 },
        ));
        theme::focus(ui, &response);
        if highlighted {
            let caption = if !group && crate::viewport::runtime(editor) {
                marker
                    .name
                    .rsplit(" / ")
                    .next()
                    .unwrap_or(&marker.name)
                    .to_owned()
            } else if group {
                label.clone()
            } else {
                marker
                    .connections()
                    .map_or_else(|| label.clone(), |ends| format!("{label}\n{ends}"))
            };
            let galley = ui.painter().layout(
                caption,
                ui::typography::semibold(12.),
                theme::TEXT.color(),
                230.,
            );
            let size = galley.size() + egui::vec2(14., 10.);
            let right = rect.right_top() + egui::vec2(8., 0.);
            let left = rect.left_top() - egui::vec2(size.x + 8., 0.);
            let label_rect = [right, left, rect.left_bottom() + egui::vec2(0., 6.)]
                .into_iter()
                .map(|p| egui::Rect::from_min_size(p, size))
                .find(|r| {
                    bounds.contains_rect(*r)
                        && !reserved.iter().any(|other| other.expand(3.).intersects(*r))
                });
            if let Some(rect) = label_rect {
                captions.push((rect, galley));
                reserved.push(rect);
            }
        }
        owns |= response.contains_pointer();
        if group {
            widgets::submenu::popup(&response, |ui| {
                widgets::submenu::section(ui, &format!("{} nearby references", members.len()));
                let query_id = response.id.with("reference-filter");
                let mut query = ui
                    .ctx()
                    .data_mut(|d| d.get_temp_mut_or_default::<String>(query_id).clone());
                widgets::text_field::search(ui, &mut query, "Find reference", "Find a reference…");
                ui.ctx()
                    .data_mut(|d| d.insert_temp(query_id, query.clone()));
                egui::ScrollArea::vertical()
                    .max_height(280.)
                    .show(ui, |ui| {
                        let mut shown = 0;
                        let query = query.to_lowercase();
                        for (candidate, _) in &members {
                            let label = candidate.label();
                            let connections = candidate.connections();
                            if !label.to_lowercase().contains(&query)
                                && !connections
                                    .as_ref()
                                    .is_some_and(|ends| ends.to_lowercase().contains(&query))
                            {
                                continue;
                            }
                            shown += 1;
                            let description = connections
                                .as_deref()
                                .unwrap_or("Open this exact reference in the viewport.");
                            if widgets::submenu::command(
                                ui,
                                candidate.icon,
                                &label,
                                "",
                                interactive,
                                description,
                            ) {
                                activate = Some(candidate.clone());
                            }
                            if let Some(ends) = connections {
                                ui.horizontal(|ui| {
                                    ui.add_space(28.);
                                    ui.weak(ends);
                                });
                            }
                        }
                        if shown == 0 {
                            ui.weak("No matching references");
                        }
                    });
            });
            response.on_hover_text(format!("{} nearby references. Open to find a specific capability or Joint. Selected references always remain individually visible.",members.len()));
        } else {
            if response.clicked() {
                activate = Some(marker.clone());
            }
            let detail = marker.connections().unwrap_or_else(|| {
                if marker.located {
                    "Leader points to the authored frame."
                } else {
                    "Applies to the whole Solid. Leader points to its origin."
                }
                .to_owned()
            });
            let action = if crate::viewport::runtime(editor) {
                "inspect the captured reference"
            } else {
                "reveal its owning properties"
            };
            response.on_hover_text(format!("{label}\n{detail}\nSelect to {action}."));
        }
    }
    // Leaders sit under every badge and caption, so clustered reference lines never cross icons.
    for (rect, selected, color, highlighted, icon, count) in badges {
        ui.painter().rect_filled(
            rect,
            8.,
            if selected {
                theme::SELECTED.color()
            } else {
                theme::SURFACE.color()
            },
        );
        ui.painter().rect_stroke(
            rect,
            8.,
            egui::Stroke::new(if highlighted { 1.5 } else { 1. }, color),
            egui::StrokeKind::Inside,
        );
        ui::icons::paint(ui.painter(), rect.center(), icon, color);
        if count > 0 {
            let center = rect.right_top() + egui::vec2(-2., 2.);
            ui.painter()
                .circle_filled(center, 9., theme::SELECTED.color());
            ui.painter().text(
                center,
                egui::Align2::CENTER_CENTER,
                if count > 99 {
                    "99+".into()
                } else {
                    count.to_string()
                },
                egui::FontId::proportional(10.),
                theme::TEXT.color(),
            );
        }
    }
    for (rect, galley) in captions {
        ui::annotations::paint(ui.painter(), rect, || {
            ui.painter().rect_filled(rect, 5., theme::SURFACE.color());
            ui.painter()
                .galley(rect.min + egui::vec2(7., 5.), galley, theme::TEXT.color());
        });
    }
    if let Some(marker) = activate {
        if crate::viewport::runtime(editor) {
            crate::run_ui::inspect_marker(editor, marker.selection);
        } else {
            if let Some(section) = match marker.kind {
                "Actuation" => Some("joint-actuation"),
                "Encoder" => Some("joint-encoder"),
                "Brake" => Some("joint-brake"),
                _ => None,
            } {
                ui.ctx()
                    .data_mut(|d| d.insert_temp(egui::Id::new(section).with("reveal"), true));
            }
            let local = marker.address.scope == editor.occurrence;
            super::relationships::navigate(
                editor,
                if local {
                    marker.address.object
                } else {
                    marker.owner
                },
            );
        }
    }
    owns
}
