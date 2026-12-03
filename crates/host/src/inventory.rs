//! Parse bounded Linux OS and package facts independently of their source.

use std::collections::{BTreeMap, btree_map::Entry};

use serde::{Deserialize, Serialize};

use crate::{Installed, apt};

pub(crate) const OS_LIMIT: usize = 64 * 1024;
pub(crate) const ARCHITECTURE_LIMIT: usize = 64;
pub(crate) const PACKAGES_LIMIT: usize = 4 * 1024 * 1024;

#[derive(Debug)]
pub struct Inventory {
    pub(crate) os: OperatingSystem,
    pub(crate) architecture: String,
    pub(crate) packages: BTreeMap<String, Vec<Installed>>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OperatingSystem {
    pub id: Option<String>,
    pub version_id: Option<String>,
    pub version_codename: Option<String>,
    pub pretty_name: Option<String>,
}

impl Inventory {
    /// Read the OS-release data, native dpkg architecture and fixed query output.
    /// Each package row contains Package, Version, Architecture, State and Error Flag
    /// separated by tabs, in that order.
    pub fn from_probe(os: &[u8], architecture: &[u8], packages: &[u8]) -> Result<Self, String> {
        let architecture = text(architecture, ARCHITECTURE_LIMIT, "dpkg native architecture")?
            .strip_suffix('\n')
            .filter(|value| valid_native_architecture(value))
            .ok_or("Invalid dpkg native architecture.")?;
        Ok(Self {
            os: operating_system(text(os, OS_LIMIT, "OS-release data")?)?,
            architecture: architecture.into(),
            packages: installed(text(packages, PACKAGES_LIMIT, "dpkg package inventory")?)?,
        })
    }
}

impl OperatingSystem {
    pub(super) fn valid_report(&self) -> bool {
        let mut bytes = 0;
        for value in [
            &self.id,
            &self.version_id,
            &self.version_codename,
            &self.pretty_name,
        ]
        .into_iter()
        .filter_map(Option::as_deref)
        {
            if value.chars().any(char::is_control) {
                return false;
            }
            bytes += value.len();
        }
        bytes <= OS_LIMIT
    }
}

fn text<'a>(bytes: &'a [u8], limit: usize, name: &str) -> Result<&'a str, String> {
    if bytes.len() > limit {
        return Err(format!("{name} exceeds its byte limit."));
    }
    std::str::from_utf8(bytes).map_err(|_| format!("{name} is not UTF-8."))
}

pub(super) fn valid_native_architecture(value: &str) -> bool {
    value != "all" && valid_architecture(value)
}

fn valid_architecture(value: &str) -> bool {
    !value.is_empty()
        && value.len() < ARCHITECTURE_LIMIT
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

pub(super) fn valid_installed(name: &str, version: &str, architecture: &str) -> bool {
    valid_architecture(architecture)
        && format!("{name}={version}")
            .parse::<apt::Requirement>()
            .is_ok()
}

fn operating_system(text: &str) -> Result<OperatingSystem, String> {
    let mut os = OperatingSystem::default();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (name, value) = line
            .split_once('=')
            .ok_or("Invalid OS-release assignment.")?;
        let field = match name {
            "ID" => &mut os.id,
            "VERSION_ID" => &mut os.version_id,
            "VERSION_CODENAME" => &mut os.version_codename,
            "PRETTY_NAME" => &mut os.pretty_name,
            _ => continue,
        };
        // The OS-release format uses the last assignment for a repeated key.
        *field =
            Some(os_value(value).ok_or_else(|| format!("Invalid OS-release value for {name}."))?);
    }
    Ok(os)
}

fn os_value(value: &str) -> Option<String> {
    if value.chars().any(char::is_control) {
        return None;
    }
    if let Some(single) = value.strip_prefix('\'') {
        let single = single.strip_suffix('\'')?;
        return (!single.contains('\'')).then(|| single.into());
    }
    if let Some(double) = value.strip_prefix('"') {
        let mut chars = double.strip_suffix('"')?.chars();
        let mut decoded = String::new();
        while let Some(character) = chars.next() {
            match character {
                '"' => return None,
                '\\' => {
                    let escaped = chars.next()?;
                    if !matches!(escaped, '\\' | '"' | '$' | '`') {
                        decoded.push('\\');
                    }
                    decoded.push(escaped);
                }
                character => decoded.push(character),
            }
        }
        return Some(decoded);
    }
    (!value.chars().any(|character| {
        character.is_whitespace() || matches!(character, '"' | '\'' | '\\' | '$' | '`')
    }))
    .then(|| value.into())
}

fn installed(text: &str) -> Result<BTreeMap<String, Vec<Installed>>, String> {
    if !text.is_empty() && !text.ends_with('\n') {
        return Err("Truncated dpkg package inventory.".into());
    }
    let mut unique = BTreeMap::new();
    for (index, row) in text.lines().enumerate() {
        let invalid = || format!("Invalid dpkg package inventory at row {}.", index + 1);
        let mut fields = row.split('\t');
        let (Some(name), Some(version), Some(architecture), Some(state), Some(flag), None) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        ) else {
            return Err(invalid());
        };
        if !matches!(
            state,
            "not-installed"
                | "config-files"
                | "half-installed"
                | "unpacked"
                | "half-configured"
                | "triggers-awaited"
                | "triggers-pending"
                | "installed"
        ) || !matches!(flag, "ok" | "reinstreq")
        {
            return Err(invalid());
        }
        if state != "installed" || flag != "ok" {
            continue;
        }
        if !valid_installed(name, version, architecture) {
            return Err(invalid());
        }
        match unique.entry((name, architecture)) {
            Entry::Vacant(entry) => {
                entry.insert(version);
            }
            Entry::Occupied(_) => return Err(invalid()),
        }
    }
    let mut packages = BTreeMap::<String, Vec<Installed>>::new();
    for ((name, architecture), version) in unique {
        packages.entry(name.into()).or_default().push(Installed {
            architecture: architecture.into(),
            version: version.into(),
        });
    }
    Ok(packages)
}
