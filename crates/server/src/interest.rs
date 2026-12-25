//! What the game is told about the world: things that appear, and changes to them. Several go together in one frame.
use crate::codec::{pack, unpack, Read, Write};

pub const FRAME: [u8; 4] = [0x10, 0x03, 0x00, 0x01];
pub const APPEAR: [u8; 4] = [0x10, 0x03, 0x00, 0x02];
pub const CHANGE: [u8; 4] = [0x10, 0x03, 0x00, 0x05];
/// More parts than anything in the game has.
const MOST_PARTS: u32 = 4096;

/// Something new in the world, with everything there is to know about it, sorted by part number.
#[derive(Clone, Debug, PartialEq)]
pub struct Appear {
    pub number: i32,
    pub key: u64,
    pub parts: Vec<(i32, Vec<u8>)>,
    /// The game shows it once its clock has reached this.
    pub since: u32,
}

/// New values in one part of something.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub key: u64,
    pub part: i32,
    pub data: Vec<u8>,
}

impl Appear {
    pub fn write(&self, out: &mut Vec<u8>) {
        let mut body = Vec::new();
        body.signed(self.number).key(self.key).unsigned(self.parts.len() as u32);
        for (part, data) in &self.parts {
            body.signed(*part).blob(data);
        }
        body.unsigned(self.since);
        out.raw(&APPEAR).blob(&pack(&body));
    }

    pub fn read(from: &mut Read) -> Option<Self> {
        let packed = from.blob()?;
        let (body, used) = unpack(packed)?;
        let mut r = Read::new(&body);
        let (number, key, count) = (r.signed()?, r.key()?, r.unsigned()?);
        if used != packed.len() || count > MOST_PARTS {
            return None;
        }
        let mut parts = (0..count).map(|_| Some((r.signed()?, r.blob()?.to_vec()))).collect::<Option<Vec<_>>>()?;
        parts.sort_by_key(|p| p.0);
        let since = r.unsigned()?;
        (r.rest.is_empty() && parts.is_sorted_by(|a, b| a.0 < b.0)).then_some(Self { number, key, parts, since })
    }

    pub fn part(&self, part: i32) -> Option<&[u8]> {
        self.parts.binary_search_by_key(&part, |p| p.0).ok().map(|i| &self.parts[i].1[..])
    }
}

impl Change {
    pub fn write(&self, out: &mut Vec<u8>) {
        out.raw(&CHANGE).key(self.key).signed(self.part).blob(&self.data);
    }

    pub fn read(from: &mut Read) -> Option<Self> {
        Some(Self { key: from.key()?, part: from.signed()?, data: from.blob()?.to_vec() })
    }
}

/// One frame out of finished commands.
pub fn frame(commands: &[u8]) -> Vec<u8> {
    let mut out = FRAME.to_vec();
    out.blob(commands);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thing_and_a_change_go_both_ways() {
        let thing = Appear { number: -3, key: 0xffff_ffff_0000_0007, parts: vec![(2, vec![0; 40]), (5, b"\x01Grodd".to_vec()), (41, vec![])], since: 0 };
        let change = Change { key: thing.key, part: 5, data: vec![1, 2, 3] };
        let mut commands = Vec::new();
        thing.write(&mut commands);
        change.write(&mut commands);
        let frame = frame(&commands);

        let mut r = Read::new(&frame);
        assert_eq!(r.raw(4), Some(&FRAME[..]));
        let mut inside = Read::new(r.blob().unwrap());
        assert_eq!((inside.raw(4), Appear::read(&mut inside)), (Some(&APPEAR[..]), Some(thing.clone())));
        assert_eq!((inside.raw(4), Change::read(&mut inside)), (Some(&CHANGE[..]), Some(change)));
        assert!(inside.rest.is_empty() && r.rest.is_empty());
        assert_eq!((thing.part(5), thing.part(6)), (Some(&b"\x01Grodd"[..]), None));
        // Cut off anywhere it is nothing, never something else.
        for size in 4..commands.len() {
            let whole = Appear::read(&mut Read::new(&commands[4..size]));
            assert!(whole.is_none() || whole == Some(thing.clone()));
        }
    }
}
