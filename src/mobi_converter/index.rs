use super::{put32, vwi};

pub struct Index {
    records: Vec<Vec<u8>>,
    geometry: Vec<(String, u16)>,
    current: Vec<u8>,
    offsets: Vec<u16>,
    last_label: String,
    count: u32,
}

impl Index {
    pub fn new() -> Self {
        Self {
            records: Vec::new(),
            geometry: Vec::new(),
            current: vec![0; 192],
            offsets: Vec::new(),
            last_label: String::new(),
            count: 0,
        }
    }

    pub fn add(&mut self, label: String, control: u8, values: &[u32]) {
        // leave room for five bytes per integer and the IDXT offsets
        let upper_bound = 2 + label.len() + values.len() * 5;
        if self.current.len() + upper_bound + 4 + (self.offsets.len() + 1) * 2 > 64_504 {
            self.finish_record();
        }
        self.offsets.push(self.current.len() as u16);
        self.current.push(label.len() as u8);
        self.current.extend_from_slice(label.as_bytes());
        self.current.push(control);
        for &value in values {
            vwi(&mut self.current, value);
        }
        self.last_label = label;
        self.count += 1;
    }

    pub fn finish(mut self, tags: &[[u8; 3]], strings: Strings) -> Vec<Vec<u8>> {
        self.finish_record();
        let mut primary = vec![0; 192];
        primary[..4].copy_from_slice(b"INDX");
        for (offset, value) in [
            (4, 192),
            (16, 2),
            (24, self.records.len() as u32),
            (28, 65001),
            (32, u32::MAX),
            (36, self.count),
            (52, strings.records.len() as u32),
            (180, 192),
        ] {
            put32(&mut primary, offset, value);
        }
        primary.extend_from_slice(b"TAGX");
        primary.extend_from_slice(&(16 + tags.len() as u32 * 4).to_be_bytes());
        primary.extend_from_slice(&1u32.to_be_bytes());
        for tag in tags {
            primary.extend_from_slice(tag);
            primary.push(0);
        }
        primary.extend_from_slice(&[0, 0, 0, 1]);
        self.offsets.clear();
        for (label, count) in self.geometry {
            self.offsets.push(primary.len() as u16);
            primary.push(label.len() as u8);
            primary.extend_from_slice(label.as_bytes());
            primary.extend_from_slice(&count.to_be_bytes());
        }
        primary.resize(primary.len().next_multiple_of(4), 0);
        let idxt = primary.len() as u32;
        put32(&mut primary, 20, idxt);
        primary.extend_from_slice(b"IDXT");
        for offset in self.offsets {
            primary.extend_from_slice(&offset.to_be_bytes());
        }
        primary.resize(primary.len().next_multiple_of(4), 0);
        self.records.insert(0, primary);
        for mut record in strings.records {
            record.resize(record.len().next_multiple_of(4), 0);
            self.records.push(record);
        }
        self.records
    }

    fn finish_record(&mut self) {
        let count = self.offsets.len() as u16;
        self.current[..4].copy_from_slice(b"INDX");
        put32(&mut self.current, 4, 192);
        put32(&mut self.current, 12, 1);
        self.current
            .resize(self.current.len().next_multiple_of(4), 0);
        let idxt = self.current.len() as u32;
        put32(&mut self.current, 20, idxt);
        put32(&mut self.current, 24, self.offsets.len() as u32);
        self.current[28..36].fill(0xff);
        self.current.extend_from_slice(b"IDXT");
        for offset in self.offsets.drain(..) {
            self.current.extend_from_slice(&offset.to_be_bytes());
        }
        self.current
            .resize(self.current.len().next_multiple_of(4), 0);
        self.geometry
            .push((std::mem::take(&mut self.last_label), count));
        self.records
            .push(std::mem::replace(&mut self.current, vec![0; 192]));
    }
}

pub struct Strings {
    records: Vec<Vec<u8>>,
}

impl Strings {
    pub fn new() -> Self {
        Self {
            records: Vec::new(),
        }
    }

    pub fn add(&mut self, text: &str) -> u32 {
        if self
            .records
            .last()
            .is_none_or(|r| r.len() + text.len() + 5 > 64_512)
        {
            self.records.push(Vec::new());
        }
        let record_index = self.records.len() - 1;
        let current = self.records.last_mut().unwrap();
        let offset = (record_index * 0x10000 + current.len()) as u32;
        vwi(current, text.len() as u32);
        current.extend_from_slice(text.as_bytes());
        offset
    }
}
