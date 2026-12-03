// Compiled into a relocatable object. The workstation reads only the bounded record bytes.
struct Record {
    data: [u8; 1536],
    len: usize,
}

impl Record {
    const fn read(settings: Option<phoxal::api::ConfigurationMetadata>) -> Self {
        let mut record = Self {
            data: [0; 1536],
            len: 0,
        };
        record.append(b"PHXSET\x01");
        let Some(settings) = settings else {
            record.append(&[0]);
            return record;
        };
        assert!(
            !settings.fields.is_empty() && settings.fields.len() <= 8,
            "Driver settings must declare between one and eight fields"
        );
        record.append(&[settings.fields.len() as u8]);
        record.text(settings.id, 192);
        let mut index = 0;
        while index < settings.fields.len() {
            let field = &settings.fields[index];
            record.text(field.name, 64);
            record.text(field.unit, 32);
            record.append(&field.min.to_le_bytes());
            record.append(&field.max.to_le_bytes());
            record.append(&field.default.to_le_bytes());
            index += 1;
        }
        record
    }

    const fn text(&mut self, value: &str, maximum: usize) {
        assert!(
            !value.is_empty() && value.len() <= maximum,
            "A Driver setting ID, name or unit exceeds its supported bounds"
        );
        self.append(&[value.len() as u8]);
        self.append(value.as_bytes());
    }

    const fn append(&mut self, bytes: &[u8]) {
        let mut index = 0;
        while index < bytes.len() {
            self.data[self.len] = bytes[index];
            self.len += 1;
            index += 1;
        }
    }

    const fn bytes<const N: usize>(&self) -> [u8; N] {
        let mut result = [0; N];
        let mut index = 0;
        while index < N {
            result[index] = self.data[index];
            index += 1;
        }
        result
    }
}
