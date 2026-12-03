// Compiled into the private Rust contract wrapper. No program code is executed to read this data.
mod phoxal_port_inventory {
    use phoxal::{
        behavior::{SettingDefault, SettingField},
        payload::Schema,
        port::{Contract, Delivery, Direction, Endpoint, Kind, NamedPort},
    };

    const CAPACITY: usize = 128 * 1024;
    const HEADER: &[u8] = b"PHXPORT\x07";
    const FAILED: usize = HEADER.len();
    const COUNT: usize = FAILED + 1;
    const ROWS: usize = COUNT + 2;
    const MAX_PATH: usize = 128;
    const MAX_NODES: usize = 4096;
    const MAX_PAYLOAD_DEPTH: usize = 16;

    pub(super) struct Table {
        bytes: [u8; CAPACITY],
        pub len: usize,
        count: u16,
        nodes: usize,
        failed: bool,
    }

    impl Table {
        pub(super) const fn capture(owners: &[(&[NamedPort], &[SettingField])]) -> Self {
            let mut table = Self {
                bytes: [0; CAPACITY],
                len: 0,
                count: 0,
                nodes: 0,
                failed: false,
            };
            table.push_bytes(HEADER);
            table.len = ROWS;
            table.failed = owners.len() > MAX_NODES;
            let mut index = 0;
            while index < owners.len() && !table.failed {
                table.ports(
                    index as u16,
                    owners[index].0,
                    &mut [0; MAX_PATH],
                    0,
                    0,
                    true,
                );
                index += 1;
            }
            let counts = table.len;
            table.push_bytes(&[0; 2]);
            let mut fields = 0u16;
            index = 0;
            while index < owners.len() && !table.failed {
                let settings = owners[index].1;
                let mut field = 0;
                while field < settings.len() && !table.failed {
                    if fields as usize == MAX_NODES {
                        table.failed = true;
                        break;
                    }
                    table.setting(index as u16, &settings[field]);
                    fields += 1;
                    field += 1;
                }
                index += 1;
            }
            if table.failed {
                table.bytes[FAILED] = 1;
                table.len = ROWS;
            } else {
                let [low, high] = table.count.to_le_bytes();
                table.bytes[COUNT] = low;
                table.bytes[COUNT + 1] = high;
                let [low, high] = fields.to_le_bytes();
                table.bytes[counts] = low;
                table.bytes[counts + 1] = high;
            }
            table
        }

        pub(super) const fn bytes<const N: usize>(&self) -> [u8; N] {
            let mut output = [0; N];
            let mut index = 0;
            while index < N {
                output[index] = self.bytes[index];
                index += 1;
            }
            output
        }

        const fn push_bytes(&mut self, bytes: &[u8]) {
            if self.failed || bytes.len() > CAPACITY - self.len {
                self.failed = true;
                return;
            }
            let mut index = 0;
            while index < bytes.len() {
                self.bytes[self.len] = bytes[index];
                self.len += 1;
                index += 1;
            }
        }

        const fn text(&mut self, bytes: &[u8]) {
            if bytes.len() > MAX_PATH {
                self.failed = true;
                return;
            }
            self.push_bytes(&[bytes.len() as u8]);
            self.push_bytes(bytes);
        }

        const fn long_text(&mut self, text: &str) {
            if text.len() > u16::MAX as usize {
                self.failed = true;
                return;
            }
            self.push_bytes(&(text.len() as u16).to_le_bytes());
            self.push_bytes(text.as_bytes());
        }

        const fn setting(&mut self, owner: u16, field: &SettingField) {
            self.push_bytes(&owner.to_le_bytes());
            self.text(field.name.as_bytes());
            self.long_text(field.description);
            self.setting_shape(field.schema, 0);
            self.push_bytes(&[field.public as u8]);
            match field.default {
                None => self.push_bytes(&[0]),
                Some(SettingDefault::Json(value)) => {
                    self.push_bytes(&[1]);
                    self.long_text(value);
                }
                Some(SettingDefault::Quantity(value)) => {
                    self.push_bytes(&[2]);
                    self.push_bytes(&value.to_le_bytes());
                }
            }
            match field.range {
                None => self.push_bytes(&[0]),
                Some((min, max)) => {
                    self.push_bytes(&[1]);
                    self.push_bytes(&min.to_le_bytes());
                    self.push_bytes(&max.to_le_bytes());
                }
            }
        }

        const fn setting_shape(&mut self, schema: Schema, depth: usize) {
            match schema {
                Schema::Bool => self.push_bytes(&[1]),
                Schema::Integer { bits, signed } => self.push_bytes(&[2, bits, signed as u8]),
                Schema::Float { bits } => self.push_bytes(&[3, bits]),
                Schema::Quantity { unit } => {
                    self.push_bytes(&[4]);
                    self.text(unit.as_bytes());
                }
                Schema::String => self.push_bytes(&[5]),
                Schema::Optional(item) if depth < 4 => {
                    self.push_bytes(&[6]);
                    self.setting_shape(*item, depth + 1);
                }
                Schema::Sequence {
                    item,
                    length: Some(length),
                } if depth == 0 && length <= 8 => {
                    self.push_bytes(&[7, length as u8]);
                    self.setting_shape(*item, depth + 1);
                }
                _ => self.push_bytes(&[0]),
            }
        }

        const fn ports(
            &mut self,
            owner: u16,
            ports: &[NamedPort],
            path: &mut [u8; MAX_PATH],
            prefix: usize,
            depth: usize,
            parent_public: bool,
        ) {
            if depth == 16 {
                self.failed = true;
                return;
            }
            let mut index = 0;
            while index < ports.len() && !self.failed {
                let field = &ports[index];
                let name = field.name.as_bytes();
                let start = if prefix == 0 { 0 } else { prefix + 1 };
                self.nodes += 1;
                if self.nodes > MAX_NODES || name.is_empty() || name.len() + start > MAX_PATH {
                    self.failed = true;
                    return;
                }
                if prefix > 0 {
                    path[prefix] = b'.';
                }
                let mut offset = 0;
                while offset < name.len() {
                    path[start + offset] = name[offset];
                    offset += 1;
                }
                let length = start + offset;
                let public = parent_public && field.public;
                match field.contract {
                    Contract::Endpoint(endpoint) => {
                        self.endpoint(owner, path.split_at(length).0, endpoint, public)
                    }
                    Contract::Group(children) => {
                        self.ports(owner, children, path, length, depth + 1, public)
                    }
                }
                index += 1;
            }
        }

        const fn endpoint(&mut self, owner: u16, path: &[u8], endpoint: Endpoint, public: bool) {
            self.count += 1;
            self.push_bytes(&owner.to_le_bytes());
            self.text(path);
            self.push_bytes(&[
                match endpoint.direction {
                    Direction::Input => 0,
                    Direction::Output => 1,
                },
                match endpoint.kind {
                    Kind::Command => 0,
                    Kind::State => 1,
                    Kind::Event => 2,
                    _ => 255,
                },
                public as u8,
                match endpoint.command_delivery {
                    Some(Delivery::Command) => 1,
                    Some(Delivery::Continuous) => 2,
                    _ => 0,
                },
            ]);
            let name = match endpoint.payload_name {
                Some(name) if name.len() <= MAX_PATH => name.as_bytes(),
                _ => b"",
            };
            self.text(name);
            match endpoint.payload_rust_type {
                Some(ty) => {
                    self.push_bytes(&[1]);
                    self.long_text(ty.package);
                    self.long_text(ty.version);
                    self.long_text(ty.path);
                }
                None => self.push_bytes(&[0]),
            }
            self.payload(endpoint.payload, 0);
        }

        const fn payload(&mut self, schema: Schema, depth: usize) {
            if self.failed {
                return;
            }
            if depth == MAX_PAYLOAD_DEPTH {
                self.push_bytes(&[255]);
                return;
            }
            let child = depth + 1;
            match schema {
                Schema::Unit => self.push_bytes(&[0]),
                Schema::Bool => self.push_bytes(&[1]),
                Schema::Integer { bits, signed } => self.push_bytes(&[2, bits, signed as u8]),
                Schema::Float { bits } => self.push_bytes(&[3, bits]),
                Schema::Quantity { unit } => {
                    self.push_bytes(&[4]);
                    self.text(unit.as_bytes());
                }
                Schema::String => self.push_bytes(&[5]),
                Schema::Camera { rgb } => self.push_bytes(&[6, rgb as u8]),
                Schema::Optional(item) => {
                    self.push_bytes(&[7]);
                    self.payload(*item, child);
                }
                Schema::Sequence { item, length: None } => {
                    self.push_bytes(&[8]);
                    self.payload(*item, child);
                }
                Schema::Sequence {
                    item,
                    length: Some(length),
                } => {
                    self.push_bytes(&[9]);
                    self.push_bytes(&(length as u64).to_le_bytes());
                    self.payload(*item, child);
                }
                Schema::Tuple(items) if items.len() <= MAX_NODES => {
                    self.push_bytes(&[10]);
                    self.push_bytes(&(items.len() as u16).to_le_bytes());
                    let mut index = 0;
                    while index < items.len() && !self.failed {
                        self.payload(*items[index], child);
                        index += 1;
                    }
                }
                Schema::Record(members) if members.len() <= MAX_NODES => {
                    self.push_bytes(&[11]);
                    self.push_bytes(&(members.len() as u16).to_le_bytes());
                    let mut index = 0;
                    while index < members.len() && !self.failed {
                        let member = &members[index];
                        self.text(member.name.as_bytes());
                        self.payload(*member.schema, child);
                        index += 1;
                    }
                }
                Schema::Enum(variants) if variants.len() <= MAX_NODES => {
                    self.push_bytes(&[12]);
                    self.push_bytes(&(variants.len() as u16).to_le_bytes());
                    let mut index = 0;
                    while index < variants.len() && !self.failed {
                        let variant = &variants[index];
                        self.text(variant.name.as_bytes());
                        self.push_bytes(&[variant.payload.is_some() as u8]);
                        if let Some(payload) = variant.payload {
                            self.payload(*payload, child);
                        }
                        index += 1;
                    }
                }
                _ => self.push_bytes(&[255]),
            }
        }
    }
}
