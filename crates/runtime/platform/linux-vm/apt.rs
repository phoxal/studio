//! The package selector shared by Studio and the trusted guest provisioner.

use std::{
    fmt,
    io::{self, BufRead as _, BufReader},
    str::FromStr,
};

pub const REQUEST_HEADER: &str = "PHOXAL-APT-1";
pub const MAX_PACKAGES: usize = 128;
pub const REQUEST_LIMIT: usize = 32 * 1024;
pub const SYSROOT_REQUEST_FILE: &str = "sysroot-apt";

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

pub fn encode_request(packages: &[Requirement]) -> io::Result<String> {
    use std::fmt::Write as _;
    let mut wire = format!("{REQUEST_HEADER}\n");
    for package in packages {
        writeln!(wire, "{package}").expect("writing to a String");
    }
    wire.push('\n');
    if packages.is_empty() || packages.len() > MAX_PACKAGES || wire.len() > REQUEST_LIMIT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "APT request is out of bounds",
        ));
    }
    Ok(wire)
}

pub fn read_request(source: impl io::Read) -> io::Result<Vec<Requirement>> {
    let mut input = BufReader::new(source.take(REQUEST_LIMIT as u64));
    let mut line = String::new();
    input.read_line(&mut line)?;
    if line.strip_suffix('\n') != Some(REQUEST_HEADER) {
        return Err(io::Error::other("invalid APT requirements request"));
    }
    let mut packages = Vec::new();
    loop {
        line.clear();
        input.read_line(&mut line)?;
        let selector = line
            .strip_suffix('\n')
            .ok_or_else(|| io::Error::other("truncated APT requirements request"))?;
        if selector.is_empty() && !packages.is_empty() {
            return Ok(packages);
        }
        if packages.len() == MAX_PACKAGES {
            return Err(io::Error::other("too many APT requirements"));
        }
        packages.push(selector.parse().map_err(io::Error::other)?);
    }
}
