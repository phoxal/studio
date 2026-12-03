use super::RelativeOccurrencePath;
use crate::model::identity::ObjectId;

/// The authored native environment of a Host, separate from its simulation profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostTarget {
    pub os: ObjectId,
    pub arch: ObjectId,
    pub environment: ObjectId,
    pub rust_target: ObjectId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InterfaceKind {
    Usb,
    Rs485,
    Ethernet,
    Gpio,
}

impl InterfaceKind {
    pub(super) fn parse(value: &str) -> Option<Self> {
        match value {
            "usb" => Some(Self::Usb),
            "rs485" => Some(Self::Rs485),
            "ethernet" => Some(Self::Ethernet),
            "gpio" => Some(Self::Gpio),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Usb => "usb",
            Self::Rs485 => "rs485",
            Self::Ethernet => "ethernet",
            Self::Gpio => "gpio",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Usb => "USB",
            Self::Rs485 => "RS485",
            Self::Ethernet => "Ethernet",
            Self::Gpio => "GPIO",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PhysicalInterface {
    pub(crate) id: ObjectId,
    pub(crate) kind: InterfaceKind,
    /// A local Host that owns this interface. Other interfaces belong to the Component.
    pub(crate) host: Option<ObjectId>,
    pub(crate) usb_role: Option<UsbRole>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UsbRole {
    Host,
    Device,
}

/// A public physical interface on a Component occurrence in a System.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct InterfaceRef {
    pub occurrence: RelativeOccurrencePath,
    pub interface: ObjectId,
}

impl InterfaceRef {
    pub fn parse(value: &str) -> Option<Self> {
        let (occurrence, interface) = value.split_once('.')?;
        Some(Self {
            occurrence: RelativeOccurrencePath::parse(occurrence)?,
            interface: ObjectId::new(interface).ok()?,
        })
    }
}

impl std::fmt::Display for InterfaceRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}", self.occurrence, self.interface)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HardwareRequirement {
    pub id: ObjectId,
    pub interface: ObjectId,
    pub kind: InterfaceKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InterfaceRoute {
    pub(crate) id: ObjectId,
    pub(crate) from: ObjectId,
    pub(crate) to: ObjectId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
/// An authored physical cable between two Component interfaces in a System.
pub struct Wire {
    pub id: ObjectId,
    pub from: InterfaceRef,
    pub to: InterfaceRef,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PhysicalConnectivity {
    pub(crate) interfaces: Vec<PhysicalInterface>,
    pub(crate) routes: Vec<InterfaceRoute>,
    pub(crate) wires: Vec<Wire>,
}

#[cfg(test)]
mod tests {
    use crate::source::{Definition, Edit, SourceDocument};

    #[test]
    fn driver_and_computing_edits_keep_the_physical_contracts() {
        let document = SourceDocument::parse(r#"
            <component schema="1" uid="uid://3x376xv5tvtm4fqum3a4ajrega">
              <computing id="board" profile="phoxal.virtual.v1" os="linux" arch="aarch64" environment="ubuntu-24-04" rust_target="aarch64-unknown-linux-gnu"/>
              <interface id="host_pin" kind="gpio" host="board"/>
              <interface id="pin" kind="gpio"/>
              <driver manifest="driver/Cargo.toml" tick_ns="10000000" memory_bytes="65536" fuel_per_callback="1000000">
                <hardware_requirement id="signal" interface="pin" kind="gpio"/>
              </driver>
            </component>"#).unwrap();
        let Definition::Assembly(before) = document.definition() else {
            panic!("expected Component")
        };
        let mut driver = before.integration.driver.clone().unwrap();
        driver.tick_ns *= 2;
        let board = before.computing[0].clone();

        let changed = document
            .apply(&Edit::SetDriver(Some(driver.clone())))
            .unwrap()
            .apply(&Edit::SetComputing(board.clone()))
            .unwrap();
        assert!(changed.is_valid(), "{:?}", changed.issues());
        let Definition::Assembly(after) = changed.definition() else {
            panic!("expected Component")
        };
        assert_eq!(after.integration.driver.as_ref(), Some(&driver));
        assert_eq!(after.computing.as_slice(), std::slice::from_ref(&board));
        assert!(changed.apply(&Edit::Remove(board.id)).is_err());
        assert!(
            changed
                .apply(&Edit::Remove(
                    driver.hardware_requirements[0].interface.clone()
                ))
                .is_err()
        );
    }
}
