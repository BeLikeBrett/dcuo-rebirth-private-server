//! The parts something in the world is made of: numbered fields, each with a fixed kind of value.
use crate::codec::{Read, Write};
use Kind::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    U8,
    /// Half a float, kept as its two bytes.
    Half,
    ThreeHalf,
    U32,
    ThreeU32,
    U64,
    /// Compact numbers.
    Signed,
    Unsigned,
    Key,
    Text,
    /// Changes to a list or a table, one after another.
    List,
    Table,
    /// An object that isn't there. The ones that are have never been seen.
    Absent,
}

/// Which kind a field is. Parts and fields that aren't here haven't been worked out yet.
fn kind(part: i32, field: u8) -> Option<Kind> {
    Some(match (part, field) {
        (2, 0..=2 | 15) => U8,
        (2, 3) => Half,
        (2, 4 | 16 | 17) => Signed,
        (2, 5..=11 | 18) => U32,
        (2, 12..=14 | 21) => ThreeHalf,
        (2, 19 | 20) => Key,
        (2, 22) => ThreeU32,
        (5, 0..=4 | 60 | 61) => U8,
        (5, 5 | 6 | 62 | 63) => Signed,
        (5, 7) => Unsigned,
        (5, 8..=23 | 64..=66) => U32,
        (5, 24..=50 | 67) => Text,
        (5, 51..=55) => List,
        (5, 56..=59) => Table,
        (6, 0) => U32,
        (6, 1) => Text,
        // The last eight fields of part 5 on their own.
        (6, 2..=9) => return kind(5, field + 58),
        (8, 0..=2) => Signed,
        (8, 3..=6) => U64,
        (11, 0..=8) => Half,
        (11, 9) => List,
        (11, 10..=12) => Table,
        (15, 0..=12) => U8,
        (15, 13..=25) => Signed,
        (15, 26 | 27) => U32,
        (15, 28) => List,
        (15, 29 | 30) => Table,
        (18, 0 | 1) => U8,
        (18, 2..=4) => Signed,
        (18, 5..=8) => U32,
        (18, 9) => Text,
        (18, 10 | 11) => List,
        (19, 0) => ThreeU32,
        (24, 0 | 1) => Half,
        (24, 2 | 3) => Signed,
        (24, 4..=6) => Unsigned,
        (24, 7) => List,
        (24, 8 | 9) => Table,
        (33, 0) => List,
        (33, 1 | 2) => Table,
        (78, 0) => Key,
        (78, 1) => Absent,
        _ => return None,
    })
}

/// Steps over one value and returns its bytes.
fn value<'a>(kind: Kind, r: &mut Read<'a>) -> Option<&'a [u8]> {
    let start = r.rest;
    match kind {
        U8 => r.raw(1).map(drop),
        Half => r.raw(2).map(drop),
        U32 => r.raw(4).map(drop),
        ThreeHalf => r.raw(6).map(drop),
        U64 => r.raw(8).map(drop),
        ThreeU32 => r.raw(12).map(drop),
        Signed => r.signed().map(drop),
        Unsigned => r.unsigned().map(drop),
        Key => r.key().map(drop),
        Text => r.text().map(drop),
        Absent => (r.u32()? == u32::MAX).then_some(()),
        List | Table => {
            let count = r.u16()?;
            r.u16()?;
            (0..count).try_for_each(|_| change(kind, r.blob()?))
        }
    }?;
    Some(&start[..start.len() - r.rest.len()])
}

/// One change: what it does, then what it needs for that.
fn change(kind: Kind, change: &[u8]) -> Option<()> {
    let (what, data) = change.split_first()?;
    let fits = match (kind, what) {
        // all of it, one more, the last one off, one out, empty, one replaced, count from new
        (List, 1 | 2) => data.len() >= 2,
        (List, 3 | 5 | 7) => data.is_empty(),
        (List, 4) => data.len() == 2,
        (List, 6) => data.len() >= 4,
        // all of it, one set, one out, empty, count from new
        (Table, 1) => data.len() >= 2,
        (Table, 3) => data.len() >= 10,
        (Table, 4) => data.len() == 8,
        (Table, 5 | 6) => data.is_empty(),
        _ => true,
    };
    fits.then_some(())
}

/// A part taken apart. Values stay as the bytes they were.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Part<'a>(pub Vec<(u8, &'a [u8])>);

impl<'a> Part<'a> {
    pub fn read(part: i32, data: &'a [u8]) -> Option<Self> {
        let mut r = Read::new(data);
        let fields = (0..r.u8()?).map(|_| {
            let field = r.u8()?;
            Some((field, value(kind(part, field)?, &mut r)?))
        }).collect::<Option<Vec<_>>>()?;
        r.rest.is_empty().then_some(Self(fields))
    }

    pub fn write(&self) -> Vec<u8> {
        let mut out = vec![self.0.len() as u8];
        for (field, value) in &self.0 {
            out.raw(&[*field]).raw(value);
        }
        out
    }

    pub fn get(&self, field: u8) -> Option<Read<'a>> {
        self.0.iter().find(|f| f.0 == field).map(|f| Read::new(f.1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_goes_both_ways() {
        let mut data = vec![4, 2, 1, 4];
        data.signed(-1).raw(&[9]).text(b"NAME").raw(&[6, 0, 0, 0, 9]);
        let part = Part::read(6, &data).unwrap();
        assert_eq!((part.get(9).unwrap().text(), part.get(4).unwrap().signed(), part.get(5)), (Some(&b"NAME"[..]), Some(-1), None));
        assert_eq!(part.write(), data);
        assert!((0..data.len()).all(|size| Part::read(6, &data[..size]).is_none()));
        assert_eq!(Part::read(6, &[1, 10, 0]), None, "a field nobody knows");
    }

    #[test]
    fn changes_to_a_table() {
        // Two changes: emptied, then one entry set.
        let mut data = vec![1, 1, 0, 2, 0, 7];
        data.blob(&[5]).blob(&[3, 0, 0, 0, 0, 0, 0, 0, 1, 0, 9, 1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(Part::read(33, &data).unwrap().write(), data);
        let mut wrong = vec![1, 1, 0, 1, 0, 7];
        wrong.blob(&[4, 1]);
        assert_eq!(Part::read(33, &wrong), None, "taking one out needs its name");
    }
}

impl PartialEq for Read<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.rest == other.rest
    }
}

impl std::fmt::Debug for Read<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} bytes", self.rest.len())
    }
}
