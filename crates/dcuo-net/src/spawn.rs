//! Just enough of the world messages to see who a spawn describes.
use crate::wire::be32;

pub const FRAME: [u8; 4] = [0x10, 0x03, 0x00, 0x01];
const RELEVANT: [u8; 4] = [0x10, 0x03, 0x00, 0x02];
/// Only real players have this component. It holds their name and league.
pub const PLAYER_COMPONENT: i64 = 46;
/// What somebody looks like, players and characters of the game alike.
const LOOK_COMPONENT: i64 = 5;
const MAX_UNPACKED: usize = 16 << 20;

/// Unpacks the game's zero-run / seven-byte-mask compression. Returns (data, bytes used).
pub fn unpack(b: &[u8]) -> Option<(Vec<u8>, usize)> {
    unpack_noting(b, |_, _| ())
}

/// Tells `note` where every byte that isn't zero came from: (place in the data, place in the input).
fn unpack_noting(b: &[u8], mut note: impl FnMut(usize, usize)) -> Option<(Vec<u8>, usize)> {
    let size = u32::from_le_bytes(b.get(..4)?.try_into().ok()?) as usize;
    // Every input byte yields at most 127 output bytes.
    if size > MAX_UNPACKED || size > b.len() * 127 {
        return None;
    }
    let (mut out, mut at) = (Vec::with_capacity(size), 4);
    while out.len() < size {
        let tag = *b.get(at)?;
        at += 1;
        if tag < 0x80 {
            if tag == 0 || out.len() + tag as usize > size {
                return None;
            }
            out.resize(out.len() + tag as usize, 0);
            continue;
        }
        for bit in 0..(size - out.len()).min(7) {
            if tag & (1 << bit) == 0 {
                out.push(0);
            } else {
                note(out.len(), at);
                out.push(*b.get(at)?);
                at += 1;
            }
        }
    }
    Some((out, at))
}

/// Compact integer: a tag nibble or byte, then the value. Returns (value, next offset).
fn compact(b: &[u8], at: usize, signed: bool) -> Option<(i64, usize)> {
    let first = *b.get(at)?;
    let (mut tag, mut value) = if first >> 4 != 0 { (first >> 4, (first & 15) as i64) } else { (first & 15, 0) };
    let negative = signed && tag > 5;
    if negative {
        tag -= 5;
    }
    if tag > 5 {
        return None;
    }
    let end = at + 1 + (tag as usize).saturating_sub(1);
    for byte in b.get(at + 1..end)? {
        value = value << 8 | *byte as i64;
    }
    Some((if negative { -value } else { value }, end))
}

fn blob(b: &[u8], at: usize) -> Option<(&[u8], usize)> {
    let end = (at + 4).checked_add(be32(b, at)? as usize)?;
    Some((b.get(at + 4..end)?, end))
}

/// Component number and its data.
pub type Component = (i64, Vec<u8>);

fn components(body: &[u8]) -> Option<Vec<Component>> {
    let (_, at) = compact(body, 0, true)?;
    let (_, at) = compact(body, at, true)?;
    let (_, at) = compact(body, at, true)?;
    let (count, mut at) = compact(body, at, false)?;
    let mut out = Vec::new();
    for _ in 0..count {
        let (id, next) = compact(body, at, true)?;
        let (data, next) = blob(body, next)?;
        out.push((id, data.to_vec()));
        at = next;
    }
    Some(out)
}

/// Which entity a spawn describes: its id as it is written in messages, two compact numbers.
fn entity(body: &[u8]) -> Option<&[u8]> {
    let (_, start) = compact(body, 0, true)?;
    let (_, middle) = compact(body, start, true)?;
    let (_, end) = compact(body, middle, true)?;
    body.get(start..end)
}

/// The packed block of a spawn command at the start of `command`, unpacked.
fn spawn_body(command: &[u8]) -> Option<Vec<u8>> {
    let (packed, _) = blob(command, 4)?;
    unpack(packed).filter(|(_, used)| *used == packed.len()).map(|(body, _)| body)
}

/// The ids of the real players a frame message brings in.
pub fn players(frame: &[u8]) -> Vec<Vec<u8>> {
    frame.windows(4).enumerate().skip(8).filter(|(_, w)| *w == RELEVANT).filter_map(|(at, _)| {
        let body = spawn_body(&frame[at..])?;
        components(&body)?.iter().any(|(id, _)| *id == PLAYER_COMPONENT).then(|| entity(&body).map(<[u8]>::to_vec))?
    }).collect()
}

/// The ids of everything a frame message brings into sight, each as it is written in messages.
pub fn arrivals(frame: &[u8]) -> Vec<Vec<u8>> {
    frame.windows(4).enumerate().skip(8).filter(|(_, w)| *w == RELEVANT).filter_map(|(at, _)| entity(&spawn_body(&frame[at..])?).map(<[u8]>::to_vec)).collect()
}

/// What to do with a message that says who or what went out of sight.
#[derive(Debug, PartialEq)]
pub enum Left {
    /// It isn't such a message, or everything it names may stay.
    Keep,
    /// The message with only the ids that may stay.
    Shorter(Vec<u8>),
    /// Nothing in it may stay, or it can't be read.
    Drop,
}

/// "This went out of sight" (one id) and "these went out of sight" (a list) name things by id, also players whose
/// arrival was never recorded: somebody who already stood there when the recording began, or whose arrival was
/// dropped. Only ids `known` says yes to stay.
pub fn left(message: &[u8], known: impl Fn(&[u8]) -> bool) -> Left {
    let one = message.starts_with(&[0x10, 0x03, 0x00, 0x03]);
    if !one && !message.starts_with(&[0x10, 0x03, 0x00, 0x04]) {
        return Left::Keep;
    }
    let read = || {
        let (count, mut at) = if one { (1, 4) } else { compact(message, 4, false)? };
        let (mut kept, mut out) = (0u8, Vec::new());
        for _ in 0..count {
            let (_, start) = compact(message, at, true)?;
            let (_, middle) = compact(message, start, true)?;
            let (_, end) = compact(message, middle, true)?;
            if known(&message[start..end]) {
                kept += 1;
                out.extend(&message[at..end]);
            }
            at = end;
        }
        // Lists this long don't happen; a count is written as one byte up to 15.
        (count <= 15).then_some((count, kept, out, at))
    };
    match read() {
        Some((count, kept, _, _)) if kept as i64 == count => Left::Keep,
        Some((_, kept, entries, rest)) if kept > 0 && !one => Left::Shorter([&message[..4], &[0x10 | kept], &entries[..], &message[rest..]].concat()),
        _ => Left::Drop,
    }
}

/// The id of the character a character sheet belongs to.
pub fn sheet_owner(message: &[u8]) -> Option<Vec<u8>> {
    entity(&spawn_body(message)?).map(<[u8]>::to_vec)
}

/// Both halves of an id written as two compact numbers.
pub fn halves(id: &[u8]) -> Option<(u32, u32)> {
    let (high, middle) = compact(id, 0, true)?;
    let (low, end) = compact(id, middle, true)?;
    (end == id.len()).then_some((high as u32, low as u32))
}

/// Where the second half of an id starts.
pub fn middle(id: &[u8]) -> Option<usize> {
    compact(id, 0, true).map(|(_, at)| at)
}

/// Lets `change` edit the message and everything packed in it, in place. It must keep zero bytes zero and others not, because
/// that is what the packing is made of.
pub fn edit(message: &mut [u8], change: impl Fn(&mut [u8])) {
    for at in 4..message.len().saturating_sub(12) {
        let Some((range, body, from)) = blob(message, at).filter(|(d, _)| d.len() >= 8).and_then(|(data, end)| {
            let mut from = Vec::new();
            let (body, used) = unpack_noting(data, |to, at| from.push((to, at)))?;
            (used == data.len()).then_some((end - data.len(), body, from))
        }) else { continue };
        let mut new = body.clone();
        change(&mut new);
        for (to, at) in from {
            message[range + at] = new[to];
        }
    }
    change(message);
}

/// The spawns inside a frame message. `None` for a spawn that could not be read.
pub fn spawns(frame: &[u8]) -> Vec<Option<Vec<Component>>> {
    frame.windows(4).enumerate().skip(8).filter(|(_, w)| *w == RELEVANT).filter_map(|(at, _)| {
        // The same four bytes can turn up inside other data; a real spawn has a packed block after them.
        let (packed, _) = blob(frame, at + 4)?;
        let (body, used) = unpack(packed)?;
        (used == packed.len()).then(|| components(&body))
    }).collect()
}

/// The name shown over a head: field 40 of component 5, always followed by field 41.
pub fn display_name(parts: &[Component]) -> Option<&[u8]> {
    let (_, look) = parts.iter().find(|(id, _)| *id == LOOK_COMPONENT)?;
    (0..look.len()).filter(|at| look[*at] == 40).find_map(|at| {
        let (n, start) = compact(look, at + 1, false)?;
        let end = start.checked_add(usize::try_from(n).ok().filter(|n| (3..=64).contains(n))?)?;
        look.get(start..end).filter(|t| look.get(end) == Some(&41) && t.iter().all(|c| *c >= 0x20 && *c != 0x7f))
    })
}

/// Text fields: a compact length, then that many readable characters.
pub fn strings(b: &[u8], min: usize) -> Vec<&[u8]> {
    let (mut out, mut at) = (Vec::new(), 0);
    while at < b.len() {
        let field = compact(b, at, false).and_then(|(n, start)| {
            let end = start.checked_add(usize::try_from(n).ok().filter(|n| (min..=64).contains(n))?)?;
            b.get(start..end).filter(|t| t.iter().all(|c| *c >= 0x20 && *c != 0x7f) && t.iter().any(u8::is_ascii_alphanumeric))
        });
        at += 1;
        if let Some(t) = field {
            out.push(t);
        }
    }
    out
}

/// The message itself plus everything packed inside it, so a text search misses nothing.
pub fn views(message: &[u8]) -> Vec<Vec<u8>> {
    let packed = (4..message.len().saturating_sub(12)).filter_map(|at| {
        let (data, _) = blob(message, at).filter(|(d, _)| d.len() >= 8)?;
        unpack(data).filter(|(_, used)| *used == data.len()).map(|(body, _)| body)
    });
    std::iter::once(message.to_vec()).chain(packed).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(data: &[u8]) -> Vec<u8> {
        let mut out = (data.len() as u32).to_le_bytes().to_vec();
        for chunk in data.chunks(7) {
            let mask = chunk.iter().enumerate().filter(|(_, b)| **b != 0).fold(0x80, |m, (i, _)| m | 1 << i);
            out.push(mask);
            out.extend(chunk.iter().filter(|b| **b != 0));
        }
        out
    }

    #[test]
    fn a_display_name_is_read_from_a_look() {
        let mut look = vec![0x10, 39, 0x12, b'n', b'o', 40, 0x1b];
        look.extend(b"Night Heron");
        look.extend([41, 0x10]);
        assert_eq!(display_name(&[(2, vec![40, 0x13, b'x', b'y', b'z', 41]), (5, look.clone())]), Some(&b"Night Heron"[..]));
        look.truncate(12);
        assert_eq!(display_name(&[(5, look)]), None);
    }

    fn frame(component: u8, text: &[u8]) -> Vec<u8> {
        // scalar 1, entity (2, 3), one component, its data
        let mut body = vec![0x11, 0x12, 0x13, 0x11, 0x02, component];
        body.extend((text.len() as u32).to_be_bytes());
        body.extend(text);
        body.push(0x10);
        let packed = pack(&body);
        let mut inner = RELEVANT.to_vec();
        inner.extend((packed.len() as u32).to_be_bytes());
        inner.extend(packed);
        [&FRAME[..], &(inner.len() as u32).to_be_bytes(), &inner].concat()
    }

    #[test]
    fn finds_players_inside_packed_spawns() {
        let f = frame(46, b"Some Hero Name");
        assert!(!f.windows(9).any(|w| w == b"Some Hero"), "the raw bytes hide the name");
        let found = spawns(&f);
        assert_eq!(found, vec![Some(vec![(46, b"Some Hero Name".to_vec())])]);
        assert!(views(&f).iter().any(|v| v.windows(14).any(|w| w == b"Some Hero Name")));
    }

    #[test]
    fn a_player_id_is_found_and_changed_inside_a_packed_spawn() {
        let mut f = frame(46, b"Some Hero Name");
        assert_eq!(players(&f), vec![vec![0x12, 0x13]]);
        assert!(players(&frame(2, b"Some Hero Name")).is_empty(), "not a person");
        assert_eq!(halves(&[0x12, 0x13]), Some((2, 3)));
        let before = f.len();
        edit(&mut f, |b| {
            if let Some(at) = b.windows(2).position(|w| w == [0x12, 0x13]) {
                b[at..at + 2].copy_from_slice(&[0x17, 0x18]);
            }
        });
        assert_eq!((players(&f), f.len()), (vec![vec![0x17, 0x18]], before));
        assert_eq!(spawns(&f), vec![Some(vec![(46, b"Some Hero Name".to_vec())])]);
    }

    #[test]
    fn strings_are_read_by_length_not_by_neighbours() {
        // "Heron" with a readable byte on both sides, then a 17 character field with a two-byte length.
        let b = [&b"A\x15Heron7\0\x02\x11"[..], b"Seventeen letters"].concat();
        let found = strings(&b, 4);
        assert!(found.contains(&&b"Heron"[..]) && found.contains(&&b"Seventeen letters"[..]));
    }

    #[test]
    fn unpack_round_trip_and_damage() {
        let data: Vec<u8> = (0..200u8).map(|b| if b % 3 == 0 { 0 } else { b }).collect();
        let packed = pack(&data);
        assert_eq!(unpack(&packed), Some((data, packed.len())));
        assert_eq!(unpack(&packed[..packed.len() - 1]), None);
        assert_eq!(unpack(&[0xff, 0xff, 0xff, 0xff, 1]), None);
    }
}

#[cfg(test)]
mod left_tests {
    use super::{left, Left};

    #[test]
    fn a_list_keeps_only_what_is_known() {
        // Three things went: (13, id A), (2, id B), (13, id C), then the frame number.
        let (a, b, c) = ([0x34, 0x54, 0x97, 0x04, 0x1d, 0x6d, 0x01], [0x34, 0x54, 0x97, 0x04, 0x1d, 0x36, 0x9c], [0x34, 0x54, 0x97, 0x04, 0x1d, 0x6c, 0xb6]);
        let message = [&[0x10, 0x03, 0x00, 0x04, 0x13, 0x1d][..], &a, &[0x12], &b, &[0x1d], &c, &[0x3d, 0x77, 0x08]].concat();
        assert_eq!(left(&message, |_| true), Left::Keep);
        assert_eq!(left(&message, |_| false), Left::Drop);
        let shorter = [&[0x10, 0x03, 0x00, 0x04, 0x12, 0x1d][..], &a, &[0x1d], &c, &[0x3d, 0x77, 0x08]].concat();
        assert_eq!(left(&message, |id| id != b), Left::Shorter(shorter));
        assert_eq!(left(&message[..12], |_| true), Left::Drop);
        assert_eq!(left(&[0x10, 0x03, 0x00, 0x05, 1, 2], |_| false), Left::Keep);
    }

    #[test]
    fn one_thing_stays_or_goes() {
        let message = [0x10, 0x03, 0x00, 0x03, 0x1d, 0x34, 0x54, 0x97, 0x04, 0x1d, 0x6d, 0x01, 0x11, 0x12];
        assert_eq!(left(&message, |_| true), Left::Keep);
        assert_eq!(left(&message, |_| false), Left::Drop);
    }
}
