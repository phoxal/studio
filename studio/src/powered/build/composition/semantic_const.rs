// Generated with the typed witnesses. Studio reads only the selected contract's constant bytes.
struct ReviewRecord {
    bytes: [u8; 4096],
    len: usize,
    overflow: bool,
}

impl ReviewRecord {
    const fn new(tag: u8, revision: u128) -> Self {
        let mut record = Self {
            bytes: [0; 4096],
            len: 0,
            overflow: false,
        };
        record.push(b"PHXPAIR\x03");
        record.push(&[tag]);
        record.push(&revision.to_le_bytes());
        record
    }

    const fn push(&mut self, value: &[u8]) {
        if self.overflow || value.len() > self.bytes.len() - self.len {
            self.overflow = true;
            return;
        }
        let mut i = 0;
        while i < value.len() {
            self.bytes[self.len] = value[i];
            self.len += 1;
            i += 1;
        }
    }

    const fn bytes<const N: usize>(&self) -> [u8; N] {
        let mut result = [0; N];
        let mut i = 0;
        while i < N {
            result[i] = self.bytes[i];
            i += 1;
        }
        result
    }

    #[cfg(feature = "structural")]
    const fn decimal(&mut self, mut number: usize) {
        let mut digits = [0; 20];
        let mut start = digits.len();
        loop {
            start -= 1;
            digits[start] = b'0' + (number % 10) as u8;
            number /= 10;
            if number == 0 {
                break;
            }
        }
        self.push(digits.split_at(start).1);
    }

    #[cfg(feature = "structural")]
    const fn payload_identity(&mut self, port: phoxal::port::Endpoint) {
        if let Some(ty) = port.payload_rust_type {
            self.push(ty.path.as_bytes());
            self.push(b" (");
            self.push(ty.package.as_bytes());
            self.push(b" ");
            self.push(ty.version.as_bytes());
            self.push(b")");
        } else if let Some(name) = port.payload_name {
            self.push(name.as_bytes());
        }
        self.push(&[0]);
    }

    #[cfg(feature = "structural")]
    const fn schema(&mut self, value: &phoxal::payload::Schema, depth: u8) {
        use phoxal::payload::Schema;
        if depth == 24 || self.overflow {
            self.overflow = true;
            return;
        }
        match value {
            Schema::Unit => self.push(b"()"),
            Schema::Bool => self.push(b"bool"),
            Schema::Integer { bits, signed } => {
                self.push(if *signed { b"i" } else { b"u" });
                self.decimal(*bits as usize);
            }
            Schema::Float { bits } => {
                self.push(b"f");
                self.decimal(*bits as usize);
            }
            Schema::Quantity { unit } => {
                self.push(b"quantity<");
                self.push(unit.as_bytes());
                self.push(b">");
            }
            Schema::String => self.push(b"string"),
            Schema::Camera { rgb } => {
                self.push(if *rgb { b"RGB frame" } else { b"Depth frame" });
            }
            Schema::Optional(item) => {
                self.push(b"optional<");
                self.schema(item, depth + 1);
                self.push(b">");
            }
            Schema::Sequence { item, length } => {
                self.push(b"[");
                self.schema(item, depth + 1);
                if let Some(length) = length {
                    self.push(b"; ");
                    self.decimal(*length);
                }
                self.push(b"]");
            }
            Schema::Tuple(items) => {
                self.push(b"(");
                let mut i = 0;
                while i < items.len() && !self.overflow {
                    if i > 0 {
                        self.push(b", ");
                    }
                    self.schema(items[i], depth + 1);
                    i += 1;
                }
                self.push(b")");
            }
            Schema::Record(members) => {
                self.push(b"{");
                let mut i = 0;
                while i < members.len() && !self.overflow {
                    if i > 0 {
                        self.push(b", ");
                    }
                    self.push(members[i].name.as_bytes());
                    self.push(b": ");
                    self.schema(members[i].schema, depth + 1);
                    i += 1;
                }
                self.push(b"}");
            }
            Schema::Enum(variants) => {
                self.push(b"enum {");
                let mut i = 0;
                while i < variants.len() && !self.overflow {
                    if i > 0 {
                        self.push(b", ");
                    }
                    self.push(variants[i].name.as_bytes());
                    if let Some(item) = variants[i].payload {
                        self.push(b"(");
                        self.schema(item, depth + 1);
                        self.push(b")");
                    }
                    i += 1;
                }
                self.push(b"}");
            }
            _ => self.overflow = true,
        }
    }
}

#[cfg(feature = "structural")]
const fn structural_record(
    from_fields: &'static [phoxal::port::NamedPort],
    from_path: &str,
    to_fields: &'static [phoxal::port::NamedPort],
    to_path: &str,
    identity: &str,
) -> ReviewRecord {
    use phoxal::port::Kind;
    let (from, _) = phoxal::port::endpoint_contract(from_fields, from_path)
        .expect("source must name a leaf port");
    let (to, _) = phoxal::port::endpoint_contract(to_fields, to_path)
        .expect("destination must name a leaf port");
    if !from.payload.wire_matches(&to.payload) {
        return ReviewRecord::new(3, 0);
    }
    let revision = confirmed_revision(from_fields, from_path, to_fields, to_path, identity);
    let mut record = ReviewRecord::new(2, revision);
    let family: &[u8] = match from.kind {
        Kind::Command => b"Command ",
        Kind::State => b"State ",
        Kind::Event => b"Event ",
        _ => b"",
    };
    record.payload_identity(from);
    record.payload_identity(to);
    let prefix = record.len;
    if record.overflow || prefix > record.bytes.len() / 2 {
        // Very long paths still get a schema and links to the source packages.
        record = ReviewRecord::new(2, revision);
        record.push(&[0, 0]);
    }
    let prefix = record.len;
    record.push(family);
    record.schema(&from.payload, 0);
    if record.overflow {
        record.len = prefix;
        record.overflow = false;
        record.push(family);
        record.push(b"See the Rust declarations for the full wire schema.");
    }
    record
}

#[used]
#[unsafe(link_section = ".phox_review")]
static PHOXAL_PAIR_REVIEW: [u8; PAIR_REVIEW.len] = PAIR_REVIEW.bytes();
