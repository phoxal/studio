//! Read checked Rust port declarations and connection reviews from generated objects.
use object::{BinaryFormat, Object, ObjectKind, ObjectSection};

pub(super) const MAX_OBJECT_BYTES: usize = 16 * 1024 * 1024;
const MAX_INVENTORY_BYTES: usize = 1024 * 1024;

#[derive(Clone, Copy)]
pub(super) enum Section {
    Ports,
    PairReview,
    DriverSettings,
}

impl Section {
    fn label(self) -> &'static str {
        match self {
            Self::Ports => "port inventory",
            Self::PairReview => "connection review",
            Self::DriverSettings => "Driver settings",
        }
    }

    fn name(self) -> &'static [u8] {
        match self {
            Self::Ports => b".phox_ports",
            Self::PairReview => b".phox_review",
            Self::DriverSettings => b".phox_settings",
        }
    }

    fn maximum(self) -> usize {
        match self {
            Self::Ports => MAX_INVENTORY_BYTES,
            Self::PairReview => 4096,
            Self::DriverSettings => 1536,
        }
    }
}

pub(super) fn read_section(bytes: &[u8], expected: Section) -> Result<Vec<u8>, String> {
    read(bytes, expected, ObjectKind::Relocatable)
}

pub(super) fn read_executable_ports(bytes: &[u8]) -> Result<Vec<u8>, String> {
    read(bytes, Section::Ports, ObjectKind::Executable)
}

fn read(bytes: &[u8], expected: Section, kind: ObjectKind) -> Result<Vec<u8>, String> {
    let label = expected.label();
    let file =
        object::File::parse(bytes).map_err(|error| format!("Invalid {label} object: {error}"))?;
    if file.format() != BinaryFormat::Elf
        || file.kind() != kind
            && !(kind == ObjectKind::Executable && file.kind() == ObjectKind::Dynamic)
    {
        return Err(format!("Unexpected Linux object kind for {label}."));
    }
    let mut data = None;
    for section in file.sections() {
        if section.name_bytes().ok() != Some(expected.name()) {
            continue;
        }
        if data.is_some() {
            return Err(format!("The compiler emitted multiple {label} sections."));
        }
        if section.relocations().next().is_some() {
            return Err(format!(
                "The {label} section must contain self-contained bytes."
            ));
        }
        let bytes = section
            .data()
            .map_err(|error| format!("Cannot read the checked {label} section: {error}"))?;
        if bytes.is_empty() || bytes.len() > expected.maximum() {
            return Err(format!(
                "The {label} section is empty or exceeds its byte limit."
            ));
        }
        data = Some(bytes);
    }
    data.map(<[u8]>::to_vec)
        .ok_or_else(|| format!("The compiler did not emit a {label} section."))
}
