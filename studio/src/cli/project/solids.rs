//! Attachment endpoints visible from the System and their mechanical frames.
use crate::{
    assembly::Graph,
    source::{Endpoint, Pose},
};
use serde_json::{Value, json};

pub(super) fn inspect(graph: &Graph) -> Vec<Value> {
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
