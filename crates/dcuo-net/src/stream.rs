//! One direction of the reliable channel: orders packets, joins fragments.
use crate::wire::{self, be16, be32, FRAGMENT, RELIABLE};
use std::collections::BTreeMap;

/// Packets waiting for a missing one. The game keeps far fewer in flight.
const MAX_PENDING: usize = 4096;
const MAX_FRAGMENTED: usize = 64 << 20;

#[derive(Default)]
pub struct Stream {
    pending: BTreeMap<u64, (f64, u16, Vec<u8>)>,
    next: Option<u64>,
    fragment: Option<(usize, Vec<u8>)>,
}

impl Stream {
    /// A stream seen from its first packet.
    pub fn from_start() -> Self {
        Self { next: Some(0), ..Default::default() }
    }

    /// A stream joined part way: starts at the first whole message.
    pub fn mid_session() -> Self {
        Self::default()
    }

    /// Feeds one packet; `out` receives (time, encrypted message) in order.
    pub fn feed(&mut self, time: f64, packet: &[u8], out: &mut Vec<(f64, Vec<u8>)>) {
        let (Some(kind), Some(wire_seq)) = (be16(packet, 0), be16(packet, 2)) else { return };
        if kind != RELIABLE && kind != FRAGMENT {
            return;
        }
        let next = match self.next {
            Some(n) => n,
            None if kind == RELIABLE => *self.next.insert(wire_seq as u64),
            None => return,
        };
        // 16 bits on the wire: take the full number nearest to the one expected.
        let delta = wire_seq.wrapping_sub(next as u16) as i16 as i64;
        if delta < 0 || self.pending.len() >= MAX_PENDING {
            return;
        }
        self.pending.entry(next + delta as u64).or_insert_with(|| (time, kind, packet[4..].to_vec()));
        while let Some((time, kind, body)) = self.next.and_then(|n| self.pending.remove(&n)) {
            self.next = self.next.map(|n| n + 1);
            if kind == RELIABLE {
                deliver(time, &body, out);
                continue;
            }
            match &mut self.fragment {
                Some((_, data)) => data.extend(&body),
                None => {
                    let Some(total) = be32(&body, 0) else { continue };
                    self.fragment = Some((total as usize, body[4..].to_vec()));
                }
            }
            if self.fragment.as_ref().is_some_and(|(total, d)| d.len() >= *total || d.len() > MAX_FRAGMENTED) {
                let (_, data) = self.fragment.take().unwrap_or_default();
                deliver(time, &data, out);
            }
        }
    }

    /// Packets still waiting for a missing one.
    pub fn waiting(&self) -> usize {
        self.pending.len()
    }
}

fn deliver(time: f64, data: &[u8], out: &mut Vec<(f64, Vec<u8>)>) {
    out.extend(wire::messages(data).into_iter().map(|m| (time, m.to_vec())));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(kind: u16, seq: u16, body: &[u8]) -> Vec<u8> {
        [&kind.to_be_bytes()[..], &seq.to_be_bytes(), body].concat()
    }

    fn run(stream: &mut Stream, packets: &[Vec<u8>]) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        packets.iter().for_each(|p| stream.feed(0.0, p, &mut out));
        out.into_iter().map(|(_, m)| m).collect()
    }

    #[test]
    fn order_duplicates_and_fragments() {
        let got = run(&mut Stream::from_start(), &[
            packet(RELIABLE, 1, b"two"),
            packet(RELIABLE, 0, b"one"),
            packet(RELIABLE, 0, b"one"),
            packet(FRAGMENT, 3, b"def"),
            packet(FRAGMENT, 2, b"\0\0\0\x06abc"),
        ]);
        assert_eq!(got, [&b"one"[..], b"two", b"abcdef"]);
    }

    #[test]
    fn sequence_wraps() {
        let mut s = Stream::mid_session();
        let got = run(&mut s, &[
            packet(FRAGMENT, 0xfffd, b"tail"),
            packet(RELIABLE, 0xfffe, b"a"),
            packet(RELIABLE, 0, b"c"),
            packet(RELIABLE, 0xffff, b"b"),
        ]);
        assert_eq!(got, [b"a", b"b", b"c"]);
        assert_eq!(s.waiting(), 0);
    }
}
