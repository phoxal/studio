//! The package selector shared by Studio and the trusted guest provisioner.

use std::{fmt, str::FromStr};

pub const REQUEST_HEADER: &str = "PHOXAL-APT-1";
pub const MAX_PACKAGES: usize = 128;
pub const REQUEST_LIMIT: usize = 32 * 1024;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Requirement {
    pub name: String,
    pub version: Option<String>,
}

impl FromStr for Requirement {
    type Err = &'static str;

    fn from_str(selector: &str) -> Result<Self, Self::Err> {
        let (name, version) = match selector.split_once('=') {
            Some((name, version)) => (name, Some(version)),
            None => (selector, None),
        };
        let valid_name_byte = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
        if !(2..=128).contains(&name.len())
            || !valid_name_byte(name.as_bytes()[0])
            || !name
                .bytes()
                .all(|byte| valid_name_byte(byte) || b"+.-".contains(&byte))
            || version.is_some_and(|version| {
                !(1..=128).contains(&version.len())
                    || !version.as_bytes()[0].is_ascii_digit()
                    || !version
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"+.~-:".contains(&byte))
            })
        {
            return Err("expected a Debian package name or package=version");
        }
        Ok(Self {
            name: name.into(),
            version: version.map(str::to_owned),
        })
    }
}

impl fmt::Display for Requirement {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.write_str(&self.name)?;
        if let Some(version) = &self.version {
            write!(output, "={version}")?;
        }
        Ok(())
    }
}
