//! Read declared Rust ports and settings from the contract object's private section.

use crate::source::{PortPath, PortReference, RelativeOccurrencePath, SimulationMapping};
use phoxal::port::{Delivery, Direction};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    sync::Arc,
};

const INVENTORY_SOURCE: &str = include_str!("inventory_const.rs");
const HEADER: &[u8] = b"PHXPORT\x07";
const INVALID: &str = "The checked Rust declarations are malformed.";

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Port {
    pub reference: PortReference,
    pub direction: Direction,
    pub kind: &'static str,
    pub command_delivery: Option<Delivery>,
    pub public: bool,
    pub simulation: bool,
    pub payload: Arc<Payload>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Payload {
    name: Option<String>,
    pub shape: PayloadShape,
    pub rust_type: Option<RustType>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct RustType {
    pub package: String,
    pub version: String,
    pub path: String,
}

impl Payload {
    pub(crate) fn label(&self) -> String {
        self.name.clone().unwrap_or_else(|| self.shape.label())
    }
}

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "kind", content = "detail", rename_all = "snake_case")]
pub(crate) enum PayloadShape {
    Unit,
    Boolean,
    Integer {
        bits: u8,
        signed: bool,
    },
    Float {
        bits: u8,
    },
    Quantity(String),
    Text,
    Camera {
        rgb: bool,
    },
    Optional(Box<Self>),
    Sequence {
        length: Option<u64>,
        item: Box<Self>,
    },
    Tuple(Vec<Self>),
    Record(Vec<(String, Self)>),
    Enum(Vec<(String, Option<Self>)>),
    Unknown,
}

impl PayloadShape {
    pub(crate) fn controller_schema(&self) -> serde_json::Value {
        use serde_json::{Value, json};
        match self {
            Self::Unit => json!({"type": "unit"}),
            Self::Boolean => json!({"type": "boolean"}),
            Self::Integer { bits, signed } => {
                json!({"type": "integer", "bits": bits, "signed": signed})
            }
            Self::Float { bits } => json!({"type": "float", "bits": bits}),
            Self::Quantity(unit) => json!({"type": "quantity", "unit": unit}),
            Self::Text => json!({"type": "string"}),
            Self::Optional(item) => json!({"type": "optional", "item": item.controller_schema()}),
            Self::Sequence { length, item } => {
                json!({"type": "sequence", "length": length, "item": item.controller_schema()})
            }
            Self::Tuple(items) => {
                json!({"type": "tuple", "items": items.iter().map(Self::controller_schema).collect::<Vec<_>>()})
            }
            Self::Record(fields) => {
                json!({"type": "record", "fields": fields.iter().map(|(key, ty)| (key.clone(), ty.controller_schema())).collect::<serde_json::Map<_, _>>()})
            }
            Self::Enum(variants) => {
                json!({"type": "enum", "variants": variants.iter().map(|(key, ty)| (key.clone(), ty.as_ref().map_or(Value::Null, Self::controller_schema))).collect::<serde_json::Map<_, _>>()})
            }
            Self::Camera { rgb } => json!({"type": "camera", "rgb": rgb}),
            Self::Unknown => Value::Null,
        }
    }

    pub(crate) fn label(&self) -> String {
        match self {
            Self::Unit => "Unit".into(),
            Self::Boolean => "Boolean".into(),
            Self::Integer { bits, signed } => format!("{}{bits}", if *signed { 'i' } else { 'u' }),
            Self::Float { bits } => format!("f{bits}"),
            Self::Quantity(unit) => format!("Quantity ({unit})"),
            Self::Text => "String".into(),
            Self::Camera { rgb: true } => "RGB camera frame".into(),
            Self::Camera { rgb: false } => "Depth camera frame".into(),
            Self::Optional(_) => "Optional value".into(),
            Self::Sequence {
                length: Some(length),
                ..
            } => counted(*length, "item", "items"),
            Self::Sequence { length: None, .. } => "Sequence".into(),
            Self::Tuple(items) => counted(items.len() as u64, "item", "items"),
            Self::Record(fields) => counted(fields.len() as u64, "field", "fields"),
            Self::Enum(variants) => counted(variants.len() as u64, "variant", "variants"),
            Self::Unknown => "Type details unavailable".into(),
        }
    }
}

fn counted(count: u64, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

#[derive(Debug, Default)]
pub(crate) struct Inventory {
    pub ports: Vec<Port>,
    pub settings: BTreeMap<RelativeOccurrencePath, Vec<Setting>>,
    pub payload_manifests: BTreeMap<(String, String), String>,
}

impl Inventory {
    pub(super) fn with_payload_manifests(mut self, metadata: &serde_json::Value) -> Self {
        let Some(packages) = metadata["packages"].as_array() else {
            return self;
        };
        let payloads = self
            .ports
            .iter()
            .filter_map(|port| port.payload.rust_type.as_ref())
            .map(|ty| (&ty.package, &ty.version))
            .collect::<BTreeSet<_>>();
        for (name, version) in payloads {
            let mut candidates = packages.iter().filter(|package| {
                package["name"].as_str() == Some(name)
                    && package["version"].as_str() == Some(version)
            });
            if let Some(package) = candidates.next()
                && candidates.next().is_none()
                && package["source"].is_null()
                && let Some(manifest) = package["manifest_path"].as_str()
            {
                self.payload_manifests
                    .insert((name.clone(), version.clone()), manifest.into());
            }
        }
        self
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Setting {
    pub name: String,
    pub description: String,
    pub shape: SettingShape,
    pub public: bool,
    pub default: Option<String>,
    pub range: Option<(f64, f64)>,
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(tag = "kind", content = "detail", rename_all = "snake_case")]
pub(crate) enum SettingShape {
    Advanced,
    Boolean,
    Integer { bits: u8, signed: bool },
    Float { bits: u8 },
    Quantity(String),
    Text,
    Optional(Box<Self>),
    Array { length: usize, item: Box<Self> },
}

pub(super) struct Declaration<'a> {
    pub(super) owner: RelativeOccurrencePath,
    pub(super) rust_ports: String,
    pub(super) rust_program: Option<String>,
    pub(super) mappings: Option<&'a [SimulationMapping]>,
}

pub(super) fn append(code: &mut String, declarations: &[Declaration<'_>]) {
    code.push_str(INVENTORY_SOURCE);
    code.push_str("\nconst PHOXAL_PORT_TABLE: phoxal_port_inventory::Table = phoxal_port_inventory::Table::capture(&[\n");
    for declaration in declarations {
        let settings = declaration.rust_program.as_ref().map_or_else(
            || "&[]".into(),
            |entry| format!("<<{entry} as phoxal::behavior::Behavior>::Settings as phoxal::behavior::Settings>::FIELDS"),
        );
        writeln!(
            code,
            "    (<{} as phoxal::port::Ports>::PORTS, {settings}),",
            declaration.rust_ports,
        )
        .expect("Writing to a String cannot fail");
    }
    code.push_str(
        "]);\n\
        #[used]\n\
        #[unsafe(link_section = \".phox_ports\")]\n\
        static PHOXAL_PORTS: [u8; PHOXAL_PORT_TABLE.len] = PHOXAL_PORT_TABLE.bytes();\n",
    );
}

pub(super) fn parse(bytes: &[u8], declarations: &[Declaration<'_>]) -> Result<Inventory, String> {
    let result = parse_table(bytes, declarations).ok_or(INVALID)?;
    result.ok_or_else(|| "The checked Rust declarations exceed their supported bounds.".into())
}

fn parse_table(bytes: &[u8], declarations: &[Declaration<'_>]) -> Option<Option<Inventory>> {
    if bytes.len() > 128 * 1024 {
        return None;
    }
    let mut fields = Fields(bytes.strip_prefix(HEADER)?);
    let status = fields.byte()?;
    let count = fields.number()?;
    if status == 1 && count == 0 && fields.0.is_empty() {
        return Some(None);
    }
    if status != 0 || count > 4096 {
        return None;
    }
    let mut rows = Vec::with_capacity(count.into());
    let mut seen = BTreeSet::new();
    for _ in 0..count {
        let slot = fields.number()?;
        let declaration = declarations.get(usize::from(slot))?;
        let path = PortPath::new(fields.text()?)?;
        if !seen.insert((&declaration.owner, path.clone())) {
            return None;
        }
        let direction = match fields.byte()? {
            0 => Direction::Input,
            1 => Direction::Output,
            _ => return None,
        };
        let kind = match fields.byte()? {
            0 => "Command",
            1 => "State",
            2 => "Event",
            255 => "Other",
            _ => return None,
        };
        let public = fields.boolean()?;
        let command_delivery = match fields.byte()? {
            0 => None,
            1 => Some(Delivery::Command),
            2 => Some(Delivery::Continuous),
            _ => return None,
        };
        let name = fields.text()?;
        let rust_type = if fields.boolean()? {
            Some(RustType {
                package: fields.long_text()?.into(),
                version: fields.long_text()?.into(),
                path: fields.long_text()?.into(),
            })
        } else {
            None
        };
        let payload = Arc::new(Payload {
            name: (!name.is_empty()).then(|| name.to_owned()),
            shape: fields.payload(0)?,
            rust_type,
        });
        let simulation = declaration.mappings.is_none_or(|mappings| {
            mappings.iter().any(|mapping| {
                mapping.port == path
                    && mapping
                        .provider
                        .direction()
                        .is_none_or(|expected| expected == direction)
            })
        });
        rows.push(Port {
            reference: PortReference {
                owner: declaration.owner.clone(),
                port: path,
            },
            direction,
            kind,
            command_delivery,
            public,
            simulation,
            payload,
        });
    }
    let mut settings: BTreeMap<_, Vec<_>> = declarations
        .iter()
        .filter(|declaration| declaration.rust_program.is_some())
        .map(|declaration| (declaration.owner.clone(), Vec::new()))
        .collect();
    let count = fields.number()?;
    if count > 4096 {
        return None;
    }
    let mut seen = BTreeSet::new();
    for _ in 0..count {
        let declaration = declarations.get(usize::from(fields.number()?))?;
        declaration.rust_program.as_ref()?;
        let name = fields.text()?;
        if name.is_empty() || !seen.insert((&declaration.owner, name)) {
            return None;
        }
        settings
            .get_mut(&declaration.owner)?
            .push(fields.setting(name)?);
    }
    fields.0.is_empty().then_some(Some(Inventory {
        ports: rows,
        settings,
        payload_manifests: BTreeMap::new(),
    }))
}

struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn byte(&mut self) -> Option<u8> {
        let (&first, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(first)
    }

    fn number(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes([self.byte()?, self.byte()?]))
    }

    fn decimal(&mut self) -> Option<f64> {
        let value = f64::from_bits(self.wide_number()?);
        value.is_finite().then_some(value)
    }

    fn wide_number(&mut self) -> Option<u64> {
        let (bytes, rest) = self.0.split_at_checked(8)?;
        self.0 = rest;
        Some(u64::from_le_bytes(bytes.try_into().ok()?))
    }

    fn long_text(&mut self) -> Option<&'a str> {
        let length = usize::from(self.number()?);
        let (text, rest) = self.0.split_at_checked(length)?;
        self.0 = rest;
        std::str::from_utf8(text).ok()
    }

    fn text(&mut self) -> Option<&'a str> {
        let length = usize::from(self.byte()?);
        if length > 128 {
            return None;
        }
        let (text, rest) = self.0.split_at_checked(length)?;
        self.0 = rest;
        let text = std::str::from_utf8(text).ok()?;
        (!text.chars().any(char::is_control)).then_some(text)
    }

    fn boolean(&mut self) -> Option<bool> {
        match self.byte()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }

    fn setting(&mut self, name: &str) -> Option<Setting> {
        let description = self.long_text()?.into();
        let shape = self.setting_shape(0)?;
        let public = self.boolean()?;
        let default = match self.byte()? {
            0 => None,
            1 => Some(self.long_text()?.into()),
            2 => Some(self.decimal()?.to_string()),
            _ => return None,
        };
        let range = if self.boolean()? {
            let (min, max) = (self.decimal()?, self.decimal()?);
            if min > max {
                return None;
            }
            Some((min, max))
        } else {
            None
        };
        Some(Setting {
            name: name.into(),
            description,
            shape,
            public,
            default,
            range,
        })
    }

    fn setting_shape(&mut self, depth: usize) -> Option<SettingShape> {
        use SettingShape as Shape;
        Some(match self.byte()? {
            0 => Shape::Advanced,
            1 => Shape::Boolean,
            2 => {
                let bits = self.byte()?;
                if !matches!(bits, 8 | 16 | 32 | 64 | 128) {
                    return None;
                }
                Shape::Integer {
                    bits,
                    signed: self.boolean()?,
                }
            }
            3 => {
                let bits = self.byte()?;
                if !matches!(bits, 32 | 64) {
                    return None;
                }
                Shape::Float { bits }
            }
            4 => Shape::Quantity(self.text()?.into()),
            5 => Shape::Text,
            6 if depth < 4 => Shape::Optional(Box::new(self.setting_shape(depth + 1)?)),
            7 if depth == 0 => {
                let length = usize::from(self.byte()?);
                if length > 8 {
                    return None;
                }
                Shape::Array {
                    length,
                    item: Box::new(self.setting_shape(depth + 1)?),
                }
            }
            _ => return None,
        })
    }

    fn payload(&mut self, depth: usize) -> Option<PayloadShape> {
        use PayloadShape as Shape;
        let tag = self.byte()?;
        if depth == 16 && tag != 255 {
            return None;
        }
        let child = depth + 1;
        Some(match tag {
            0 => Shape::Unit,
            1 => Shape::Boolean,
            2 => {
                let bits = self.byte()?;
                if !matches!(bits, 8 | 16 | 32 | 64 | 128) {
                    return None;
                }
                Shape::Integer {
                    bits,
                    signed: self.boolean()?,
                }
            }
            3 => {
                let bits = self.byte()?;
                if !matches!(bits, 32 | 64) {
                    return None;
                }
                Shape::Float { bits }
            }
            4 => Shape::Quantity(self.text()?.into()),
            5 => Shape::Text,
            6 => Shape::Camera {
                rgb: self.boolean()?,
            },
            7 => Shape::Optional(Box::new(self.payload(child)?)),
            8 | 9 => {
                let length = if tag == 9 {
                    Some(self.wide_number()?)
                } else {
                    None
                };
                Shape::Sequence {
                    length,
                    item: Box::new(self.payload(child)?),
                }
            }
            10 => Shape::Tuple(self.payload_items(|fields| fields.payload(child))?),
            11 => {
                Shape::Record(self.payload_items(|fields| {
                    Some((fields.text()?.into(), fields.payload(child)?))
                })?)
            }
            12 => Shape::Enum(self.payload_items(|fields| {
                let name = fields.text()?.into();
                let value = if fields.boolean()? {
                    Some(fields.payload(child)?)
                } else {
                    None
                };
                Some((name, value))
            })?),
            255 => Shape::Unknown,
            _ => return None,
        })
    }

    fn payload_items<T>(&mut self, item: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let count = self.number()?;
        if count > 4096 || usize::from(count) > self.0.len() {
            return None;
        }
        let mut item = item;
        (0..count).map(|_| item(self)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::SimulationProvider;
    use phoxal::port::{Ports, StateOut};

    include!("inventory_const.rs");

    #[phoxal::ports]
    #[allow(dead_code)] // The generated inventory reads metadata without constructing ports.
    pub struct Group {
        pub sample: StateOut<bool>,
        pub raw: StateOut<f64>,
    }

    #[phoxal::ports]
    #[allow(dead_code)]
    pub struct DriverPorts {
        pub sensor: Group,
        private: Group,
    }

    #[phoxal::payload]
    struct Measurement {
        distance: Option<phoxal::api::Displacement>,
        source: Source,
        samples: [u16; 3],
    }

    #[phoxal::payload]
    enum Source {
        Missing,
        Sensor(u8, bool),
    }

    #[phoxal::ports]
    #[allow(dead_code)]
    struct MeasurementPorts {
        pub sample: StateOut<Measurement>,
    }

    #[test]
    fn reads_named_payloads_with_nested_fields_from_the_compiled_table() {
        use PayloadShape as Shape;
        static TABLE: phoxal_port_inventory::Table =
            phoxal_port_inventory::Table::capture(&[(MeasurementPorts::PORTS, &[])]);
        const BYTES: [u8; TABLE.len] = TABLE.bytes();
        let declarations = [Declaration {
            owner: RelativeOccurrencePath::parse("sensor").unwrap(),
            rust_ports: "MeasurementPorts".into(),
            rust_program: None,
            mappings: None,
        }];
        let inventory = parse(&BYTES, &declarations).unwrap();
        let payload = &inventory.ports[0].payload;
        assert_eq!(payload.label(), "Measurement");
        let rust_type = payload.rust_type.as_ref().unwrap();
        assert_eq!(rust_type.package, env!("CARGO_PKG_NAME"));
        assert_eq!(rust_type.version, env!("CARGO_PKG_VERSION"));
        assert!(rust_type.path.ends_with("::Measurement"));
        let Shape::Record(fields) = &payload.shape else {
            panic!("expected a record, got {:?}", payload.shape);
        };
        assert_eq!(
            fields
                .iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>(),
            ["distance", "samples", "source"]
        );
        assert_eq!(
            fields[0].1,
            Shape::Optional(Box::new(Shape::Quantity("m".into())))
        );
        assert_eq!(
            fields[1].1,
            Shape::Sequence {
                length: Some(3),
                item: Box::new(Shape::Integer {
                    bits: 16,
                    signed: false
                }),
            }
        );
        assert_eq!(
            fields[2].1,
            Shape::Enum(vec![
                ("Missing".into(), None),
                (
                    "Sensor".into(),
                    Some(Shape::Tuple(vec![
                        Shape::Integer {
                            bits: 8,
                            signed: false
                        },
                        Shape::Boolean
                    ]))
                ),
            ])
        );
        let package = serde_json::json!({
            "name": env!("CARGO_PKG_NAME"),
            "version": env!("CARGO_PKG_VERSION"),
            "source": null,
            "manifest_path": "/checkout/Cargo.toml",
        });
        let resolved = parse(&BYTES, &declarations)
            .unwrap()
            .with_payload_manifests(&serde_json::json!({"packages": [&package]}));
        assert_eq!(
            resolved
                .payload_manifests
                .values()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["/checkout/Cargo.toml"],
        );
        let ambiguous = inventory
            .with_payload_manifests(&serde_json::json!({"packages": [&package, &package]}));
        assert!(ambiguous.payload_manifests.is_empty());
        assert!(parse(&BYTES[..BYTES.len() - 3], &declarations).is_err());
    }

    #[test]
    fn remaps_compiled_driver_slots_to_exact_long_paths_and_preserves_port_visibility() {
        static TABLE: phoxal_port_inventory::Table = phoxal_port_inventory::Table::capture(&[
            (DriverPorts::PORTS, &[]),
            (DriverPorts::PORTS, &[]),
        ]);
        const BYTES: [u8; TABLE.len] = TABLE.bytes();
        let mapping = [SimulationMapping {
            port: PortPath::new("sensor.sample").unwrap(),
            provider: SimulationProvider::Custom,
        }];
        let declarations = ['a', 'b'].map(|prefix| Declaration {
            owner: RelativeOccurrencePath::parse(&format!(
                "{}/{}",
                prefix.to_string().repeat(128),
                "leaf".repeat(32)
            ))
            .unwrap(),
            rust_ports: "DriverPorts".into(),
            rust_program: None,
            mappings: Some(&mapping),
        });
        let rows = parse(&BYTES, &declarations).unwrap().ports;
        assert_eq!(rows.len(), 8);
        for (index, declaration) in declarations.iter().enumerate() {
            let ports = &rows[index * 4..index * 4 + 4];
            assert!(
                ports
                    .iter()
                    .all(|port| port.reference.owner == declaration.owner)
            );
            assert_eq!(ports.iter().filter(|port| port.public).count(), 2);
            let eligible = ports
                .iter()
                .filter(|port| port.public && port.simulation)
                .collect::<Vec<_>>();
            assert_eq!(eligible.len(), 1);
            assert_eq!(eligible[0].reference.port.as_str(), "sensor.sample");
            assert_eq!(eligible[0].direction, Direction::Output);
        }
        let mut invalid = BYTES;
        let first_row = HEADER.len() + 3;
        invalid[first_row..first_row + 2].copy_from_slice(&2u16.to_le_bytes());
        assert_eq!(parse(&invalid, &declarations).unwrap_err(), INVALID);
    }
}
