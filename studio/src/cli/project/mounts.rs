//! Attachment endpoints visible from the System and their mechanical frames.
use crate::{
    assembly::Graph,
    resolution::ResolvedRoot,
    source::{Definition, Endpoint, Kind, Pose},
};
use serde_json::{Value, json};

pub(super) fn accessible(
    system: &ResolvedRoot,
    graph: &Graph,
    strict: bool,
) -> Result<Vec<Value>, String> {
    let mut result = Vec::new();
    for occurrence in &system.occurrences {
        let scope = occurrence.path.instances.as_slice();
        let [component] = scope else { continue };
        let document = &system.definitions[&occurrence.source].document;
        if document.kind() != Kind::Component {
            continue;
        }
        let Definition::Assembly(assembly) = document.definition() else {
            continue;
        };
        let visible = assembly
            .mounts
            .iter()
            .map(|mount| &mount.id)
            .chain(assembly.mount_exports.iter().map(|mount| &mount.id));
        for mount in visible {
            let endpoint = Endpoint::Mount {
                child: component.clone(),
                mount: mount.clone(),
            };
            let mut item = json!({
                "component": component.as_str(),
                "mount": mount.as_str(),
                "name": document.object_name(mount),
                "endpoint": endpoint.to_string(),
            });
            let placement = graph.mount(scope, mount).and_then(|interface| {
                let world = graph.world(&interface)?;
                Ok((interface, world))
            });
            match placement {
                Ok((interface, world)) => {
                    item["body"] = json!(interface.body.to_string());
                    item["local_pose"] = pose(interface.frame);
                    item["system_pose"] = pose(world);
                }
                Err(error) if strict => return Err(error),
                Err(error) => item["diagnostic"] = json!(error),
            }
            result.push(item);
        }
    }
    Ok(result)
}

pub(super) fn solids(graph: &Graph) -> Vec<Value> {
    graph
        .bodies
        .values()
        .filter(|body| !body.address.scope.is_empty())
        .map(|body| {
            let endpoint = Endpoint::Body {
                path: body.address.scope.clone(),
                solid: body.address.object.clone(),
            };
            json!({
                "address": body.address.to_string(),
                "endpoint": endpoint.to_string(),
                "name": graph.names[&body.address],
                "system_pose": pose(body.pose),
            })
        })
        .collect()
}

fn pose(pose: Pose) -> Value {
    json!({
        "position_m": pose.position,
        "rotation_xyzw": pose.rotation,
    })
}
