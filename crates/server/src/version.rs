//! Talks to the version of the game the player has.
//!
//! All recordings and everything this server writes are in the format of the game of October 1, 2026. Updates change some
//! messages. Every message passes here on its way out and in, so nothing else needs to know.
//!
//! December 1, 2026: messages from 100e0257 on got new numbers, three on/off fields came into the middle of parts 5 and 6,
//! and a few messages have more at the end.
use crate::codec::{Read, Write};
use crate::interest::{self, Appear, Change, APPEAR, CHANGE, FRAME};
use crate::part::Part;
use dcuo_net::wire::be32;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Version {
    October,
    December,
}

const EFFECT: [u8; 4] = [0x10, 0x03, 0x00, 0x07];
const CONFIGURATION: u32 = 0x100e_01f5;
const DAILY_REWARDS: u32 = 0x100e_023f;
/// The event list. Its new layout isn't known, and the game does without.
const EVENTS: u32 = 0x100e_0257;
/// The same two world messages as in a frame, but on their own.
const APPEAR_ALONE: [u8; 4] = [0x10, 0x05, 0x00, 0x03];
const CHANGE_ALONE: [u8; 4] = [0x10, 0x05, 0x00, 0x02];

/// October's number to December's.
fn new_number(kind: u32) -> u32 {
    match kind {
        0x100e_0257..=0x100e_025c => kind + 12,
        0x100e_025d..=0x100e_0269 => kind + 14,
        _ => kind,
    }
}

/// The first field that moved up by three.
fn moved(part: i32) -> Option<u8> {
    match part {
        5 => Some(61),
        6 => Some(3),
        _ => None,
    }
}

fn renumber(part: i32, data: &mut Vec<u8>) {
    let Some(first) = moved(part) else { return };
    if let Some(mut fields) = Part::read(part, data) {
        fields.0.iter_mut().filter(|f| f.0 >= first).for_each(|f| f.0 += 3);
        *data = fields.write();
    }
}

fn appear(mut thing: Appear, out: &mut Vec<u8>) {
    thing.parts.iter_mut().for_each(|(part, data)| renumber(*part, data));
    thing.write(out);
}

fn change(mut change: Change, out: &mut Vec<u8>) {
    renumber(change.part, &mut change.data);
    change.write(out);
}

/// Steps over an effect on somebody: who, which, on or off, when.
fn effect(r: &mut Read) -> Option<()> {
    r.key()?;
    r.text()?;
    r.u8()?;
    r.signed().map(drop)
}

/// A frame is commands one after another without lengths. Only the ones that changed are read, the rest stays as it is.
fn frame(message: &[u8]) -> Option<Vec<u8>> {
    let body = Read::new(&message[4..]).blob()?;
    let (mut out, mut kept, mut at) = (Vec::with_capacity(body.len() + 64), 0, 0);
    while let Some(step) = body[at..].windows(4).position(|w| w[..3] == [0x10, 3, 0] && matches!(w[3], 2 | 5 | 7)) {
        at += step;
        let mut r = Read::new(&body[at + 4..]);
        let mut new = Vec::new();
        let read = match body[at + 3] {
            2 => Appear::read(&mut r).map(|a| appear(a, &mut new)),
            5 => Change::read(&mut r).map(|c| change(c, &mut new)),
            _ => effect(&mut r).map(|()| {
                new.raw(&body[at..body.len() - r.rest.len()]).key(u64::MAX);
            }),
        };
        // The same bytes can turn up inside something else. After a real command comes the end or another one.
        let next = r.rest.get(..3);
        if read.is_none() || !(r.rest.is_empty() || matches!(next, Some([0x10, 3, 0] | [0x10, 0x0e, 0..=2]))) {
            at += 1;
            continue;
        }
        out.raw(&body[kept..at]).raw(&new);
        at = body.len() - r.rest.len();
        kept = at;
    }
    out.raw(&body[kept..]);
    Some(interest::frame(&out))
}

impl Version {
    /// Only the December game knows message 100e0277.
    pub fn of(exe: &[u8]) -> Self {
        let knows = exe.windows(6).any(|w| w == [0xb8, 0x77, 0x02, 0x0e, 0x10, 0xc3]);
        if knows { Self::December } else { Self::October }
    }

    /// A message for the player's game, or none if it has to be left out.
    pub fn outgoing(self, mut message: Vec<u8>) -> Option<Vec<u8>> {
        let kind = be32(&message, 0)?;
        if self == Self::October {
            return Some(message);
        }
        match (message[..4].try_into().ok()?, kind) {
            (FRAME, _) => frame(&message),
            (head @ (APPEAR | APPEAR_ALONE), _) => alone(&message, head, |r, out| Appear::read(r).map(|a| appear(a, out))),
            (head @ (CHANGE | CHANGE_ALONE), _) => alone(&message, head, |r, out| Change::read(r).map(|c| change(c, out))),
            (EFFECT, _) => {
                message.key(u64::MAX);
                Some(message)
            }
            (_, EVENTS) => None,
            (_, CONFIGURATION) => {
                message.raw(&[0; 8]);
                Some(message)
            }
            (_, DAILY_REWARDS) => {
                message.unsigned(0);
                Some(message)
            }
            _ => {
                message[..4].copy_from_slice(&new_number(kind).to_be_bytes());
                Some(message)
            }
        }
    }

    /// A message from the player, with the number this server knows.
    pub fn incoming(self, message: &mut [u8]) {
        let Some(kind) = be32(message, 0).filter(|_| self == Self::December) else { return };
        if let Some(old) = (0x100e_0257..=0x100e_0269).find(|&old| new_number(old) == kind) {
            message[..4].copy_from_slice(&u32::to_be_bytes(old));
        }
    }
}

fn alone(message: &[u8], head: [u8; 4], write: impl Fn(&mut Read, &mut Vec<u8>) -> Option<()>) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(message.len());
    write(&mut Read::new(&message[4..]), &mut out)?;
    out[..4].copy_from_slice(&head);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Version::*;

    fn npc() -> Vec<u8> {
        let mut data = vec![3, 2, 1, 3, 7, 9];
        data.text(b"NAME");
        data
    }

    #[test]
    fn a_frame_is_translated_around_what_cannot_be_read() {
        let command = |data: Vec<u8>| {
            let mut out = Vec::new();
            Change { key: 77, part: 6, data }.write(&mut out);
            out
        };
        let unknown = b"\x10\x03\x00\x0bwhatever \x10\x03\x00\x05 looks like one";
        let mut new = npc();
        (new[3], new[5]) = (6, 12);
        let (old, new) = (command(npc()), command(new));
        let sent = Version::outgoing(December, interest::frame(&[&old[..], unknown, &old].concat())).unwrap();
        assert_eq!(sent, interest::frame(&[&new[..], unknown, &new].concat()));
        let same = interest::frame(&old);
        assert_eq!(October.outgoing(same.clone()), Some(same));
    }

    #[test]
    fn numbers_there_and_back() {
        for (old, new) in [(0x100e_025eu32, Some(0x100e_026cu32)), (0x100e_0262, Some(0x100e_0270)), (0x100e_0257, None), (0x100e_0256, Some(0x100e_0256))] {
            let sent = December.outgoing([&old.to_be_bytes()[..], b"x"].concat());
            assert_eq!(sent.as_ref().and_then(|m| be32(m, 0)), new);
            if let Some(mut m) = sent {
                December.incoming(&mut m);
                assert_eq!(be32(&m, 0), Some(old));
            }
        }
    }

    /// Compares with what the Python server made of the same messages: files of [length, old, length, new], length 0 for left out.
    #[test]
    #[ignore = "needs DCUO_PAIRS, made from recordings that stay private"]
    fn the_same_as_python() {
        let data = std::fs::read(std::env::var("DCUO_PAIRS").unwrap()).unwrap();
        let mut r = Read::new(&data);
        let (mut count, mut wrong, mut time) = (0, 0, std::time::Duration::ZERO);
        while let Some(old) = r.blob() {
            let new = r.blob().unwrap();
            let start = std::time::Instant::now();
            let ours = December.outgoing(old.to_vec()).unwrap_or_default();
            time += start.elapsed();
            count += 1;
            if ours != new {
                wrong += 1;
                if wrong < 6 {
                    println!("{:x} is {} bytes, was {}, should be {}", be32(old, 0).unwrap(), ours.len(), old.len(), new.len());
                }
            }
        }
        println!("{count} messages, {wrong} different, {:?} each", time / count);
        assert_eq!(wrong, 0);
    }
}
