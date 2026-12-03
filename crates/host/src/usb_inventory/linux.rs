use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{self, Read},
    os::unix::fs::MetadataExt as _,
    path::Path,
};

use rustix::fs::{major, minor};

use super::{Device, Location, MAX_ATTRIBUTE, Selection, valid_id, valid_port_chain, valid_text};
use crate::resources::linux_device::CharacterDevice;

const MAX_ENTRIES: usize = 4096;

pub(crate) struct Claim {
    pub(crate) device: Device,
    pub(crate) file: File,
    character: CharacterDevice,
    attachment: (u64, u64),
}

impl Claim {
    fn still_attached(&self, sys: &Path) -> bool {
        fs::symlink_metadata(&self.device.device_node)
            .ok()
            .and_then(|metadata| CharacterDevice::read(&metadata))
            .as_ref()
            == Some(&self.character)
            && kernel_identity(sys, &self.device, &self.character)
                .is_ok_and(|identity| identity == self.attachment)
    }
}

pub(super) fn inspect_at(sys: &Path) -> io::Result<Vec<Device>> {
    let system_devices = sys.join("devices");
    let usb_devices = sys.join("bus/usb/devices");
    let mut devices = Vec::new();
    for (index, entry) in fs::read_dir(&usb_devices)?.enumerate() {
        if index == MAX_ENTRIES {
            return Err(io::Error::other(
                "The USB inventory exceeds its device limit.",
            ));
        }
        let entry = entry?;
        let name = entry.file_name();
        let Some((bus, ports)) = name.to_str().and_then(|name| name.split_once('-')) else {
            continue;
        };
        // Interface entries contain a colon. Root hubs have a different name.
        if !valid_port_chain(ports)
            || !bus
                .parse::<u16>()
                .is_ok_and(|value| (1..=999).contains(&value))
        {
            continue;
        }
        match inspect_device(&entry.path(), &system_devices, bus, ports) {
            Ok(device) => devices.push(device),
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(io::Error::new(
                    error.kind(),
                    format!(
                        "Cannot inspect USB device {}: {error}",
                        entry.path().display()
                    ),
                ));
            }
        }
    }
    devices.sort_by(|first, second| {
        first
            .location
            .cmp(&second.location)
            .then(first.device_node.cmp(&second.device_node))
    });
    Ok(devices)
}

pub(super) fn claim(selection: &Selection, sys: &Path) -> Result<Claim, String> {
    let devices = inspect_selected(selection, sys).map_err(|error| error.to_string())?;
    let device = selection.review(&devices)?;
    claim_device(selection, sys, device)
}

pub(super) fn refresh(
    selection: &Selection,
    sys: &Path,
    claimed: &mut Claim,
) -> Result<bool, String> {
    if claimed.still_attached(sys) {
        return Ok(true);
    }
    let devices = inspect_selected(selection, sys).map_err(|error| error.to_string())?;
    let Some(device) = selection.matching(&devices)? else {
        return Ok(false);
    };
    // The device node may arrive after its sysfs entry. Keep the existing reservation
    // until a verified replacement is ready, and let the Provider retry on its cadence.
    match claim_device(selection, sys, device) {
        Ok(replacement) => {
            *claimed = replacement;
            Ok(true)
        }
        Err(error) => {
            tracing::debug!(%error, "Reviewed USB attachment is not available");
            Ok(false)
        }
    }
}

fn claim_device(selection: &Selection, sys: &Path, device: &Device) -> Result<Claim, String> {
    let path = Path::new(&device.device_node);
    let reserve = || -> io::Result<(File, CharacterDevice, (u64, u64))> {
        let expected = CharacterDevice::read(&path.symlink_metadata()?)
            .ok_or_else(|| io::Error::other("the USB node is not a character device"))?;
        let kernel = kernel_identity(sys, device, &expected)?;
        let file = expected.open_locked(path)?;
        if CharacterDevice::read(&path.symlink_metadata()?).as_ref() != Some(&expected)
            || kernel_identity(sys, device, &expected)? != kernel
        {
            return Err(io::Error::other("the USB device changed while opening it"));
        }
        Ok((file, expected, kernel))
    };
    let (file, character, attachment) = reserve().map_err(|error| {
        format!(
            "Cannot claim the reviewed USB device {}: {error}.",
            device.device_node
        )
    })?;
    let current = inspect_selected(selection, sys).map_err(|error| error.to_string())?;
    if selection.review(&current)? != device {
        return Err(
            "The USB identity changed while checking access. Run the USB review again.".into(),
        );
    }
    let matched = current
        .into_iter()
        .find(|current| current == device)
        .ok_or("The reviewed USB device disappeared.")?;
    Ok(Claim {
        device: matched,
        file,
        character,
        attachment,
    })
}

// Do not inventory unrelated USB devices from the resource worker. Only inspect the
// configured connector beneath each explicitly reviewed controller and companion root.
fn inspect_selected(selection: &Selection, sys: &Path) -> io::Result<Vec<Device>> {
    let system_devices = sys.join("devices");
    let usb_devices = sys.join("bus/usb/devices");
    let locations = selection
        .identities
        .iter()
        .map(|item| &item.location)
        .collect::<BTreeSet<_>>();
    let mut devices = Vec::new();
    for location in locations {
        let entries = match fs::read_dir(system_devices.join(&location.controller)) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        for (index, entry) in entries.enumerate() {
            if index == MAX_ENTRIES {
                return Err(io::Error::other(
                    "The reviewed USB controller exceeds its entry limit.",
                ));
            }
            let name = entry?.file_name();
            let Some(bus) = name
                .to_str()
                .and_then(|name| name.strip_prefix("usb"))
                .filter(|bus| {
                    bus.parse::<u16>()
                        .is_ok_and(|value| (1..=999).contains(&value))
                })
            else {
                continue;
            };
            let path = usb_devices.join(format!("{bus}-{}", location.port_chain));
            match inspect_device(&path, &system_devices, bus, &location.port_chain) {
                Ok(device) if device.location == *location => devices.push(device),
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
    }
    Ok(devices)
}

fn kernel_identity(
    sys: &Path,
    device: &Device,
    character: &CharacterDevice,
) -> io::Result<(u64, u64)> {
    let bus = Path::new(&device.device_node)
        .parent()
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
        .and_then(|name| name.parse::<u16>().ok())
        .ok_or_else(|| io::Error::other("invalid USB bus address"))?;
    let number = format!("{}:{}", major(character.number), minor(character.number));
    let location = format!("{bus}-{}", device.location.port_chain);
    let assigned = fs::metadata(sys.join("dev/char").join(number))?;
    let selected = fs::metadata(sys.join("bus/usb/devices").join(location))?;
    if (assigned.dev(), assigned.ino()) != (selected.dev(), selected.ino()) {
        return Err(io::Error::other(
            "the kernel assigns the USB node to a different device",
        ));
    }
    Ok((selected.dev(), selected.ino()))
}

fn inspect_device(
    entry: &Path,
    system_devices: &Path,
    bus: &str,
    ports: &str,
) -> io::Result<Device> {
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid USB location or descriptor.",
        )
    };
    let path = entry.canonicalize()?;
    let root_name = format!("usb{bus}");
    let root = path
        .ancestors()
        .skip(1)
        .find(|parent| parent.file_name().and_then(|name| name.to_str()) == Some(&root_name))
        .ok_or_else(invalid)?;
    let controller = root
        .parent()
        .and_then(|parent| parent.strip_prefix(system_devices).ok())
        .and_then(Path::to_str)
        .ok_or_else(invalid)?;
    let location = Location {
        controller: controller.to_owned(),
        root_hub_version: attribute(root, "version")?,
        port_chain: ports.to_owned(),
    };
    let address = attribute(&path, "devnum")?;
    let number = address
        .parse::<u8>()
        .ok()
        .filter(|value| (1..=127).contains(value))
        .ok_or_else(invalid)?;
    let vendor_id = attribute(&path, "idVendor")?;
    let product_id = attribute(&path, "idProduct")?;
    if !location.valid() || !valid_id(&vendor_id) || !valid_id(&product_id) {
        return Err(invalid());
    }
    let serial = optional_attribute(&path, "serial")?;
    let product = optional_attribute(&path, "product")?;
    if attribute(&path, "devnum")? != address {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "USB address changed during inspection.",
        ));
    }
    let bus = bus.parse::<u16>().map_err(|_| invalid())?;
    Ok(Device {
        location,
        vendor_id,
        product_id,
        serial,
        product,
        device_node: format!("/dev/bus/usb/{bus:03}/{number:03}"),
    })
}

fn attribute(path: &Path, name: &str) -> io::Result<String> {
    let mut value = String::new();
    // sysfs attributes contain cached descriptors. Bound the text before reporting it.
    File::open(path.join(name))?
        .take((MAX_ATTRIBUTE + 2) as u64)
        .read_to_string(&mut value)?;
    let value = value.trim();
    if value.len() > MAX_ATTRIBUTE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "USB descriptor is too long.",
        ));
    }
    Ok(value.to_owned())
}

fn optional_attribute(path: &Path, name: &str) -> io::Result<Option<String>> {
    match attribute(path, name) {
        Ok(value) => Ok(valid_text(&value).then_some(value)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn usb_location_survives_renumbering_and_ignores_interface_entries() {
        let directory = tempfile::tempdir().unwrap();
        let sys = directory.path();
        let index = sys.join("bus/usb/devices");
        fs::create_dir_all(&index).unwrap();
        let controller = sys.join("devices/platform/usb-controller");
        let attach = |bus: u8, address: u8| {
            let hub = controller.join(format!("usb{bus}"));
            let leaf = format!("{bus}-1.2");
            let device = hub.join(format!("{bus}-1")).join(&leaf);
            fs::create_dir_all(&device).unwrap();
            fs::write(hub.join("version"), " 2.00\n").unwrap();
            for (file, value) in [
                ("idVendor", "03e7"),
                ("idProduct", "1111"),
                ("product", "Camera"),
            ] {
                fs::write(device.join(file), value).unwrap();
            }
            fs::write(device.join("devnum"), address.to_string()).unwrap();
            symlink(&device, index.join(&leaf)).unwrap();
            symlink(
                device.join(format!("{leaf}:1.0")),
                index.join(format!("{leaf}:1.0")),
            )
            .unwrap();
            (hub, index.join(leaf))
        };
        let (hub, link) = attach(1, 4);
        let first = inspect_at(sys).unwrap();
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].device_node, "/dev/bus/usb/001/004");
        let selection = Selection::from_json(
            &serde_json::to_vec(&serde_json::json!({
                "schema": 1,
                "identities": [
                    { "location": first[0].location, "vendor_id": "03e7", "product_id": "1111" },
                    { "location": first[0].location, "vendor_id": "03e7", "product_id": "2222", "serial": "camera-operating" }
                ]
            }))
            .unwrap(),
        )
        .unwrap();
        assert_eq!(inspect_selected(&selection, sys).unwrap(), first);
        fs::remove_dir_all(hub).unwrap();
        fs::remove_file(link).unwrap();
        assert!(inspect_selected(&selection, sys).unwrap().is_empty());
        let (_, new_link) = attach(3, 10);
        let again = inspect_at(sys).unwrap();
        assert_eq!(again.len(), 1);
        assert_eq!(again[0].location, first[0].location);
        assert_eq!(again[0].device_node, "/dev/bus/usb/003/010");
        fs::write(new_link.join("idProduct"), "2222").unwrap();
        fs::write(new_link.join("serial"), "unreviewed").unwrap();
        assert!(
            selection
                .matching(&inspect_selected(&selection, sys).unwrap())
                .unwrap()
                .is_none()
        );
        fs::write(new_link.join("serial"), "camera-operating").unwrap();
        let devices = inspect_selected(&selection, sys).unwrap();
        assert_eq!(
            selection.review(&devices).unwrap().device_node,
            "/dev/bus/usb/003/010"
        );
    }
}
