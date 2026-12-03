//! Read local Linux facts using fixed, read-only operating-system interfaces.

use std::{
    fs::File,
    io,
    time::{Duration, Instant},
};

use crate::{
    inventory::{ARCHITECTURE_LIMIT, Inventory, OS_LIMIT, PACKAGES_LIMIT},
    probe::{query, read_bounded},
};

const INVENTORY_TIMEOUT: Duration = Duration::from_secs(5);
const QUERY_FIELDS: &str = concat!(
    "--showformat=",
    r"${Package}\t${Version}\t${Architecture}\t${db:Status-Status}\t${db:Status-Eflag}\n",
);

pub(super) fn capture(with_packages: bool) -> Result<Inventory, String> {
    let os_release =
        open_os_release().map_err(|error| format!("Could not open OS-release data: {error}"))?;
    let os_release = read_bounded(os_release, OS_LIMIT)
        .map_err(|error| format!("Could not read OS-release data: {error}"))?;
    let deadline = Instant::now() + INVENTORY_TIMEOUT;
    let architecture = query(
        "/usr/bin/dpkg",
        &["--print-architecture"],
        ARCHITECTURE_LIMIT,
        deadline,
    )?;
    let packages = if with_packages {
        query(
            "/usr/bin/dpkg-query",
            &["--show", QUERY_FIELDS],
            PACKAGES_LIMIT,
            deadline,
        )?
    } else {
        Vec::new()
    };
    Inventory::from_probe(&os_release, &architecture, &packages)
}

fn open_os_release() -> io::Result<File> {
    match File::open("/etc/os-release") {
        Err(error) if error.kind() == io::ErrorKind::NotFound => File::open("/usr/lib/os-release"),
        result => result,
    }
}
