//! One player's connection: packets in, messages out, and the other way around. No sockets and no clock in here.
//!
//! The game speaks Daybreak's UdpLibrary, version 3: no checksum, no scrambling, packets of at most 512 bytes and one
//! numbered channel. Messages longer than a packet are cut up. Whatever isn't confirmed in time is sent again.
use dcuo_net::wire::{self, be16, be32, FRAGMENT, MAX_RAW, RELIABLE, TERMINATE};
use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

const CLOCK_SYNC: u16 = 0x07;
const CLOCK_REFLECT: u16 = 0x08;
const ACK_ONE: u16 = 0x11;
const ACK_ALL: u16 = 0x15;

/// Packets on their way at once.
const WINDOW: usize = 48;
const RESEND_AFTER: Duration = Duration::from_millis(300);
/// The longest message a game may send. The real ones stay far below it.
const LONGEST: usize = 1 << 20;
/// How far ahead a packet may be numbered. The game has far fewer on their way.
const AHEAD: u64 = 1024;

pub struct Link {
    /// The number the game chose for this connection.
    pub code: u32,
    pub closed: bool,
    pub last_heard: Instant,
    started: Instant,
    scramble: u32,
    sent: u64,
    received: u64,
    /// Packets to put on the wire, in order.
    pub out: Vec<Vec<u8>>,
    next_in: u64,
    early: BTreeMap<u64, (u16, Vec<u8>)>,
    parts: Option<(usize, Vec<u8>)>,
    next_out: u64,
    waiting: VecDeque<(u64, Vec<u8>)>,
    unconfirmed: BTreeMap<u64, (Vec<u8>, Instant)>,
    last_sent: u64,
}

/// Numbers on the wire have 16 bits: this is the full number closest to `near`.
fn full(short: u16, near: u64) -> Option<u64> {
    near.checked_add_signed(i64::from(short.wrapping_sub(near as u16) as i16))
}

fn numbered(kind: u16, number: u64, body: &[&[u8]]) -> Vec<u8> {
    let mut p = Vec::with_capacity(MAX_RAW as usize);
    p.extend(kind.to_be_bytes());
    p.extend((number as u16).to_be_bytes());
    body.iter().for_each(|b| p.extend_from_slice(b));
    p
}

impl Link {
    /// `scramble` is a random number the game wants to see and never uses.
    pub fn new(code: u32, scramble: u32, now: Instant) -> Self {
        Self {
            code, scramble, closed: false, last_heard: now, started: now, sent: 0, received: 0, out: Vec::new(), next_in: 0, early: BTreeMap::new(),
            parts: None, next_out: 0, waiting: VecDeque::new(), unconfirmed: BTreeMap::new(), last_sent: 0,
        }
    }

    fn raw(&mut self, packet: Vec<u8>) {
        self.sent += 1;
        self.out.push(packet);
    }

    /// The answer to the game's hello.
    pub fn confirm(&mut self) {
        let mut p = wire::CONFIRM.to_be_bytes().to_vec();
        p.extend(self.code.to_be_bytes());
        p.extend(self.scramble.to_be_bytes());
        p.extend([0; 3]);                       // no checksum, no scrambling
        p.extend(MAX_RAW.to_be_bytes());
        p.extend(wire::VERSION.to_be_bytes());
        self.raw(p);
    }

    /// Takes one packet and adds the finished messages (still encrypted) to `messages`.
    pub fn packet(&mut self, packet: &[u8], now: Instant, messages: &mut Vec<Vec<u8>>) {
        self.received += 1;
        self.last_heard = now;
        let before = self.next_in;
        let mut numbered = false;
        for p in wire::packets(packet) {
            let (Some(kind), Some(short)) = (be16(p, 0), be16(p, 2)) else { continue };
            match kind {
                CLOCK_SYNC if p.len() >= 40 => self.clock(p, now),
                RELIABLE | FRAGMENT => {
                    numbered = true;
                    if let Some(n) = full(short, self.next_in).filter(|n| (self.next_in..self.next_in + AHEAD).contains(n)) {
                        self.early.entry(n).or_insert_with(|| (kind, p[4..].to_vec()));
                    }
                    self.in_order(messages);
                }
                ACK_ALL => {
                    if let Some(n) = full(short, self.last_sent) {
                        self.unconfirmed = self.unconfirmed.split_off(&(n + 1));
                    }
                    self.pump(now);
                }
                ACK_ONE => {
                    if let Some(n) = full(short, self.last_sent) {
                        self.unconfirmed.remove(&n);
                    }
                    self.pump(now);
                }
                TERMINATE => {
                    self.raw(p.to_vec());       // the official server sends it back
                    self.closed = true;
                }
                _ => {}
            }
        }
        // One confirmation for everything that came in this packet, also when it was all old news.
        if numbered && (self.next_in > before || self.next_in > 0) {
            self.raw(self::numbered(ACK_ALL, self.next_in - 1, &[]));
        }
    }

    fn clock(&mut self, p: &[u8], now: Instant) {
        let mut answer = CLOCK_REFLECT.to_be_bytes().to_vec();
        answer.extend(&p[2..4]);
        answer.extend((now.duration_since(self.started).as_millis() as u32).to_be_bytes());
        answer.extend(&p[24..40]);
        answer.extend((self.sent + 1).to_be_bytes());
        answer.extend(self.received.to_be_bytes());
        self.raw(answer);
    }

    fn in_order(&mut self, messages: &mut Vec<Vec<u8>>) {
        while let Some((kind, body)) = self.early.remove(&self.next_in) {
            self.next_in += 1;
            if kind == RELIABLE {
                messages.extend(wire::messages(&body).into_iter().map(<[u8]>::to_vec));
                continue;
            }
            match &mut self.parts {
                Some((_, all)) => all.extend(body),
                None => {
                    let total = be32(&body, 0).unwrap_or(0) as usize;
                    if total > LONGEST {
                        self.closed = true;
                        return;
                    }
                    self.parts = Some((total, body.get(4..).unwrap_or(&[]).to_vec()));
                }
            }
            if let Some((_, all)) = self.parts.take_if(|(total, all)| all.len() >= *total) {
                messages.extend(wire::messages(&all).into_iter().map(<[u8]>::to_vec));
            }
        }
    }

    /// Queues one encrypted message.
    pub fn send(&mut self, message: &[u8], now: Instant) {
        // One that starts with 0 would look like a packet of the connection itself, so it gets one more in front.
        let extra: &[u8] = if message.first() == Some(&0) { &[0] } else { &[] };
        let total = extra.len() + message.len();
        let room = MAX_RAW as usize - 4;
        if total <= room {
            self.queue(RELIABLE, &[extra, message]);
        } else {
            let (first, mut rest) = message.split_at(room - 4 - extra.len());
            self.queue(FRAGMENT, &[&(total as u32).to_be_bytes(), extra, first]);
            while !rest.is_empty() {
                let (part, after) = rest.split_at(rest.len().min(room));
                self.queue(FRAGMENT, &[part]);
                rest = after;
            }
        }
        self.pump(now);
    }

    fn queue(&mut self, kind: u16, body: &[&[u8]]) {
        self.waiting.push_back((self.next_out, numbered(kind, self.next_out, body)));
        self.next_out += 1;
    }

    fn pump(&mut self, now: Instant) {
        while self.unconfirmed.len() < WINDOW {
            let Some((n, packet)) = self.waiting.pop_front() else { return };
            self.last_sent = n;
            self.raw(packet.clone());
            self.unconfirmed.insert(n, (packet, now));
        }
    }

    /// Sends again what wasn't confirmed in time. Returns when to come back at the latest.
    pub fn tick(&mut self, now: Instant) -> Option<Instant> {
        let mut again = Vec::new();
        for (packet, at) in self.unconfirmed.values_mut() {
            if now.duration_since(*at) >= RESEND_AFTER {
                *at = now;
                again.push(packet.clone());
            }
        }
        again.into_iter().for_each(|p| self.raw(p));
        self.pump(now);
        self.unconfirmed.values().map(|(_, at)| *at + RESEND_AFTER).min()
    }

    /// Whether everything sent has arrived.
    pub fn idle(&self) -> bool {
        self.waiting.is_empty() && self.unconfirmed.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Small and repeatable: which packets get lost must be the same every time.
    struct Dice(u64);
    impl Dice {
        fn roll(&mut self, sides: u64) -> u64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 33) % sides
        }
    }

    fn pair(now: Instant) -> (Link, Link) {
        (Link::new(7, 1, now), Link::new(7, 2, now))
    }

    /// Both ends talk over a line that loses every fourth packet, doubles some and shuffles the rest.
    #[test]
    fn everything_arrives_once_and_in_order_on_a_bad_line() {
        let mut now = Instant::now();
        let (mut a, mut b) = pair(now);
        let mut dice = Dice(1);
        // Sizes around the edges of a packet, some starting with 0, and enough of them to pass number 65535.
        let sent: Vec<Vec<u8>> = (0..1500u32).map(|i| {
            let size = [16, 496, 512, 1008, 16 * (1 + dice.roll(1200) as usize)][i as usize % 5];
            let mut m = vec![(i % 3) as u8; size];
            m[1..5].copy_from_slice(&i.to_be_bytes());
            m
        }).collect();
        (a.next_out, a.last_sent, b.next_in) = (65_000, 65_000, 65_000);
        sent.iter().for_each(|m| a.send(m, now));
        let (mut got, mut nothing) = (Vec::new(), Vec::new());
        for _ in 0..200_000 {
            if a.idle() { break; }
            now += Duration::from_millis(20);
            for (from, to, inbox) in [(&mut a, &mut b, &mut got), ] {
                carry(from, to, inbox, &mut dice, now);
            }
            carry(&mut b, &mut a, &mut nothing, &mut dice, now);
            a.tick(now);
        }
        assert!(a.idle() && a.next_out > 70_000);
        assert!(got == sent, "{} of {} messages", got.len(), sent.len());
    }

    fn carry(from: &mut Link, to: &mut Link, inbox: &mut Vec<Vec<u8>>, dice: &mut Dice, now: Instant) {
        let mut line = std::mem::take(&mut from.out);
        for i in (1..line.len()).rev() {
            line.swap(i, dice.roll(i as u64 + 1) as usize);
        }
        for packet in line {
            for _ in 0..[0, 1, 1, 2][dice.roll(4) as usize] {
                assert!(packet.len() <= MAX_RAW as usize);
                to.packet(&packet, now, inbox);
            }
        }
    }

    #[test]
    fn answers_the_clock_and_the_goodbye() {
        let now = Instant::now();
        let mut link = Link::new(7, 1, now);
        link.confirm();
        assert_eq!(wire::confirmed(&link.out[0]), Some(7));
        let mut sync = vec![0u8; 40];
        sync[1] = 7;
        sync[2..4].copy_from_slice(&[9, 9]);
        sync[24..40].copy_from_slice(&[5; 16]);
        link.packet(&sync, now + Duration::from_millis(1500), &mut Vec::new());
        let answer = link.out[1].clone();
        assert_eq!((answer.len(), &answer[..8]), (40, &[0, 8, 9, 9, 0, 0, 5, 220][..]));
        assert_eq!(answer[8..24], [5; 16]);
        assert_eq!((answer[31], answer[39]), (2, 1));       // this is our second packet, and that was the first we got
        link.packet(&wire::terminate(7), now, &mut Vec::new());
        assert!(link.closed && link.out[2] == wire::terminate(7));
    }

    /// Anybody can send anything to an open port.
    #[test]
    fn nonsense_does_no_harm() {
        let now = Instant::now();
        let (mut link, mut dice, mut inbox) = (Link::new(7, 1, now), Dice(3), Vec::new());
        for _ in 0..50_000 {
            let mut p: Vec<u8> = (0..dice.roll(60)).map(|_| dice.roll(256) as u8).collect();
            if p.len() > 1 {
                (p[0], p[1]) = (0, [3, 7, 9, 13, 17, 21][dice.roll(6) as usize]);
            }
            link.packet(&p, now, &mut inbox);
            link.out.clear();
        }
        assert!(link.early.len() <= AHEAD as usize);
        // A message that claims to be 4 GB ends the connection instead of waiting for it.
        let mut link = Link::new(7, 1, now);
        link.packet(&[0, 13, 0, 0, 255, 255, 255, 255, 1], now, &mut inbox);
        assert!(link.closed);
    }
}
