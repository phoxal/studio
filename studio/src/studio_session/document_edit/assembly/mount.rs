//! Authored Component Mounts and explicit re-exports from direct children.
use phoxal::model::identity::{InstanceId, ObjectId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::source::{Edit, Mount, MountExport, MountPlacement, Pose};

use super::super::cad::SignedSide;

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub(in crate::studio_session::document_edit) enum SetMount {
    Local(LocalMount),
    StockFace(StockMount),
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::studio_session::document_edit) enum LocalMount {
    SetMount {
        /// Stable Mount ID in the integrated Component.
        id: String,
        /// Local Solid ID that owns the Mount.
        body: String,
        /// Position relative to the Solid, in metres.
        position_m: [f64; 3],
        /// Orientation relative to the Solid, as a unit quaternion in XYZW order.
        rotation_xyzw: [f64; 4],
    },
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::studio_session::document_edit) enum StockMount {
    SetMount {
        /// Stable Mount ID in the integrated Component.
        id: String,
        /// Local CAD Solid ID that owns the Mount.
        body: String,
        stock_face: StockFace,
        /// Orientation relative to the Solid, as a unit quaternion in XYZW order.
        rotation_xyzw: [f64; 4],
    },
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session::document_edit) struct StockFace {
    /// ID of the retained CAD Box base feature.
    base: String,
    /// Signed axis of the Box side.
    side: SignedSide,
    /// Coordinates along the two remaining Solid axes, in X/Y/Z order and in metres.
    anchor_m: [f64; 2],
    /// Signed outward offset from the face, in metres.
    offset_m: f64,
}

impl SetMount {
    pub(in crate::studio_session::document_edit) fn into_edit(self) -> Result<Edit, String> {
        let (id, body, placement) = match self {
            Self::Local(LocalMount::SetMount {
                id,
                body,
                position_m,
                rotation_xyzw,
            }) => (
                id,
                body,
                MountPlacement::Local(Pose {
                    position: position_m,
                    rotation: rotation_xyzw,
                }),
            ),
            Self::StockFace(StockMount::SetMount {
                id,
                body,
                stock_face,
                rotation_xyzw,
            }) => (
                id,
                body,
                MountPlacement::StockFace {
                    base: ObjectId::new(stock_face.base).map_err(|error| error.to_string())?,
                    side: stock_face.side.axis(),
                    anchor_m: stock_face.anchor_m,
                    offset_m: stock_face.offset_m,
                    rotation: rotation_xyzw,
                },
            ),
        };
        Ok(Edit::SetMount(Mount {
            id: ObjectId::new(id).map_err(|error| error.to_string())?,
            body: ObjectId::new(body).map_err(|error| error.to_string())?,
            placement,
        }))
    }
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session::document_edit) struct ExposeMount {
    /// Stable public Mount ID in the composite Component.
    id: String,
    /// Direct child occurrence exposing the target Mount.
    child: String,
    /// Visible Mount ID on that child.
    mount: String,
}

impl ExposeMount {
    pub(in crate::studio_session::document_edit) fn into_edit(self) -> Result<Edit, String> {
        Ok(Edit::SetMountExport(MountExport {
            id: ObjectId::new(self.id).map_err(|error| error.to_string())?,
            child: InstanceId::new(self.child).map_err(|error| error.to_string())?,
            mount: ObjectId::new(self.mount).map_err(|error| error.to_string())?,
        }))
    }
}
