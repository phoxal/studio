//! Published occurrence and interface identities used by local binding reviews.
use phoxal::model::identity::{InstanceId, MAX_ID_BYTES, MAX_INSTANCE_DEPTH, ObjectId};

pub(super) fn valid_requirement(occurrence: &[String], name: &str) -> bool {
    (1..=MAX_INSTANCE_DEPTH).contains(&occurrence.len())
        && occurrence
            .iter()
            .all(|part| InstanceId::new(part.as_str()).is_ok())
        && ObjectId::new(name).is_ok()
}

pub(super) fn valid_origin(value: &str) -> bool {
    if value.len() > (MAX_ID_BYTES + 1) * (MAX_INSTANCE_DEPTH + 1) {
        return false;
    }
    let Some((scope, id)) = value.rsplit_once('/') else {
        return false;
    };
    let mut scope = scope.split('/');
    scope.clone().count() <= MAX_INSTANCE_DEPTH
        && scope.all(|part| InstanceId::new(part).is_ok())
        && ObjectId::new(id).is_ok()
}
