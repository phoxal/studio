//! Select a declared Computing capability as the Project System's logical Host.

use phoxal::model::identity::ObjectId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::source::{Edit, RelativeOccurrencePath, SystemHost};

#[derive(Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct Selection {
    /// Component occurrence relative to the System, such as electronics/board.
    component: String,
    /// Computing capability ID in that Component.
    computing: String,
}

impl Selection {
    pub(in crate::studio_session) fn into_edit(self) -> Result<Edit, String> {
        let component = RelativeOccurrencePath::parse(&self.component)
            .ok_or("Use the exact relative Component occurrence path.")?;
        let computing = ObjectId::new(self.computing).map_err(|error| error.to_string())?;
        Ok(Edit::SetSystemHost(Some(SystemHost {
            component,
            computing,
        })))
    }
}

#[derive(Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct Cable {
    /// Stable cable ID. Reuse it to reconnect an existing cable.
    id: String,
    /// First Component interface, such as computer.gpio or arm/shoulder.bus.
    from: String,
    /// Second Component interface, such as indicator.signal.
    to: String,
}

impl Cable {
    pub(in crate::studio_session) fn into_edit(self) -> Result<Edit, String> {
        let endpoint = |value: &str| {
            crate::source::InterfaceRef::parse(value)
                .ok_or_else(|| format!("Invalid interface {value:?}. Use occurrence.interface."))
        };
        Ok(Edit::SetWire(crate::source::Wire {
            id: ObjectId::new(self.id).map_err(|e| e.to_string())?,
            from: endpoint(&self.from)?,
            to: endpoint(&self.to)?,
        }))
    }
}
