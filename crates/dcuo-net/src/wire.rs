//! Packets, length prefixes, multi packets and message groups.
//! Everything here reads untrusted bytes, so nothing may panic on bad input.

pub const CONNECT: u16 = 0x01;
pub const CONFIRM: u16 = 0x02;
pub const MULTI: u16 = 0x03;
pub const TERMINATE: u16 = 0x05;
pub const RELIABLE: u16 = 0x09;
pub const FRAGMENT: u16 = 0x0d;

pub const VERSION: u32 = 3;
pub const MAX_RAW: u32 = 512;
const GROUP: [u8; 2] = [0x00, 0x19];
const MAX_DEPTH: u8 = 4;

pub fn be16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

pub fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// Length prefix: 1 byte, or `ff` + 2 bytes, or `ff ff ff` + 4 bytes. Returns (length, next offset).
pub fn read_len(b: &[u8], at: usize) -> Option<(usize, usize)> {
    let n = *b.get(at)?;
    if n != 0xff {
        return Some((n as usize, at + 1));
    }
    match be16(b, at + 1)? {
        0xffff => Some((be32(b, at + 3)? as usize, at + 7)),
        n => Some((n as usize, at + 3)),
    }
}

/// Splits a run of length-prefixed parts, stopping at the first damaged one.
pub fn split_parts(body: &[u8]) -> Vec<&[u8]> {
    let (mut out, mut at) = (Vec::new(), 0);
    while let Some((n, start)) = read_len(body, at) {
        let Some(part) = start.checked_add(n).and_then(|end| body.get(start..end)) else { break };
        out.push(part);
        at = start + n;
    }
    out
}

/// Expands multi packets into the packets they carry.
pub fn packets(payload: &[u8]) -> Vec<&[u8]> {
    fn walk<'a>(p: &'a [u8], depth: u8, out: &mut Vec<&'a [u8]>) {
        if be16(p, 0) == Some(MULTI) && depth < MAX_DEPTH {
            for part in split_parts(&p[2..]) {
                walk(part, depth + 1, out);
            }
        } else {
            out.push(p);
        }
    }
    let mut out = Vec::new();
    walk(payload, 0, &mut out);
    out
}

/// Splits a delivered reliable payload into messages (still encrypted).
pub fn messages(data: &[u8]) -> Vec<&[u8]> {
    let parts = if data.starts_with(&GROUP) { split_parts(&data[2..]) } else { vec![data] };
    // A message whose encrypted form starts with 00 is sent with one more 00 in front.
    parts.into_iter().map(|m| if m.len() % 16 == 1 && m[0] == 0 { &m[1..] } else { m }).collect()
}

/// The first packet a client sends.
pub fn connect(code: u32, name: &str) -> Vec<u8> {
    let mut p = Vec::with_capacity(15 + name.len());
    p.extend(CONNECT.to_be_bytes());
    p.extend(VERSION.to_be_bytes());
    p.extend(code.to_be_bytes());
    p.extend(MAX_RAW.to_be_bytes());
    p.extend(name.as_bytes());
    p.push(0);
    p
}

/// Ends a connection politely, so the server does not keep a dead one.
pub fn terminate(code: u32) -> Vec<u8> {
    let mut p = Vec::with_capacity(8);
    p.extend(TERMINATE.to_be_bytes());
    p.extend(code.to_be_bytes());
    p.extend(0u16.to_be_bytes());
    p
}

/// The connect code a server's confirm packet answers, if this is one.
pub fn confirmed(p: &[u8]) -> Option<u32> {
    (be16(p, 0)? == CONFIRM && p.len() >= 21).then(|| be32(p, 2))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn length_prefixes() {
        assert_eq!(read_len(&[5], 0), Some((5, 1)));
        assert_eq!(read_len(&[0xff, 1, 0], 0), Some((256, 3)));
        assert_eq!(read_len(&[0xff, 0xff, 0xff, 0, 1, 0, 0], 0), Some((65536, 7)));
        assert_eq!(read_len(&[0xff, 1], 0), None);
    }

    #[test]
    fn nested_multi_and_damage() {
        let inner = [0u8, 3, 2, 0, 9, 2, 0, 6];
        let mut outer = vec![0u8, 3, inner.len() as u8];
        outer.extend(inner);
        outer.extend([2, 0, 7]);
        assert_eq!(packets(&outer), vec![&[0u8, 9][..], &[0, 6], &[0, 7]]);
        assert_eq!(split_parts(&[1, 7, 200, 1]), vec![&[7u8][..]]);
        let huge = [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff];
        assert!(split_parts(&huge).is_empty());
    }

    #[test]
    fn groups_and_the_extra_zero() {
        let mut grouped = vec![0u8, 0x19, 2, 1, 2, 17];
        grouped.extend([0u8; 17]);
        assert_eq!(messages(&grouped), vec![&[1u8, 2][..], &[0u8; 16]]);
    }

    #[test]
    fn connect_layout() {
        let p = connect(0x01020304, "x");
        assert_eq!(p, [0, 1, 0, 0, 0, 3, 1, 2, 3, 4, 0, 0, 2, 0, b'x', 0]);
    }
}
