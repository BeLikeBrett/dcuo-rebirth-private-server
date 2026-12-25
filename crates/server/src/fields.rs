//! Writing one part of something in the world: a count, then numbered fields. What kind of value a field takes is the
//! game's own business (see part.rs); these are the kinds there are.
use crate::codec::Write;

pub struct Fields(Vec<u8>);

impl Default for Fields {
    fn default() -> Self {
        Fields(vec![0])
    }
}

impl Fields {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn raw(mut self, field: u8, value: &[u8]) -> Self {
        self.0[0] += 1;
        self.0.push(field);
        self.0.extend_from_slice(value);
        self
    }

    pub fn u8(self, field: u8, value: u8) -> Self {
        self.raw(field, &[value])
    }

    pub fn u16(self, field: u8, value: u16) -> Self {
        self.raw(field, &value.to_be_bytes())
    }

    pub fn u32(self, field: u8, value: u32) -> Self {
        self.raw(field, &value.to_be_bytes())
    }

    pub fn u64(self, field: u8, value: u64) -> Self {
        self.raw(field, &value.to_be_bytes())
    }

    pub fn float(self, field: u8, value: f32) -> Self {
        self.u32(field, value.to_bits())
    }

    /// A whole number in the short form.
    pub fn signed(mut self, field: u8, value: i32) -> Self {
        self.0[0] += 1;
        self.0.push(field);
        self.0.signed(value);
        self
    }

    pub fn unsigned(mut self, field: u8, value: u32) -> Self {
        self.0[0] += 1;
        self.0.push(field);
        self.0.unsigned(value);
        self
    }

    pub fn text(mut self, field: u8, value: &[u8]) -> Self {
        self.0[0] += 1;
        self.0.push(field);
        self.0.text(value);
        self
    }

    pub fn three(self, field: u8, value: [u32; 3]) -> Self {
        self.raw(field, &value.iter().flat_map(|v| v.to_be_bytes()).collect::<Vec<u8>>())
    }

    pub fn halves(self, field: u8, value: [u16; 3]) -> Self {
        self.raw(field, &value.iter().flat_map(|v| v.to_be_bytes()).collect::<Vec<u8>>())
    }

    /// A list or table that gets all new content.
    pub fn all(self, field: u8, sequence: u16, body: &[u8]) -> Self {
        self.raw(field, &changes(sequence, &[(1, body)]))
    }

    pub fn done(self) -> Vec<u8> {
        self.0
    }
}

/// Changes to a list or table. 1: all new content. 2: one more. 3: update one. 5: empty it.
pub fn changes(sequence: u16, changes: &[(u8, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(changes.len() as u16).to_be_bytes());
    out.extend_from_slice(&sequence.to_be_bytes());
    for (kind, body) in changes {
        out.extend_from_slice(&(body.len() as u32 + 1).to_be_bytes());
        out.push(*kind);
        out.extend_from_slice(body);
    }
    out
}

/// A list of numbers as the game keeps ability and trait numbers: each with its type, 7.
pub fn numbers(values: impl IntoIterator<Item = u32>) -> Vec<u8> {
    let values: Vec<u32> = values.into_iter().collect();
    let mut out = (values.len() as u16).to_be_bytes().to_vec();
    for value in values {
        out.extend_from_slice(&[0, 7]);
        out.extend_from_slice(&value.to_be_bytes());
    }
    out
}

/// Two writings of the same part as one: the fields of both.
pub fn merge(a: &[u8], b: &[u8]) -> Vec<u8> {
    let (a, b) = (if a.is_empty() { &[0][..] } else { a }, if b.is_empty() { &[0][..] } else { b });
    [&[a[0] + b[0]], &a[1..], &b[1..]].concat()
}
