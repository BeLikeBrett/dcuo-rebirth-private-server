//! Turns captured packets into a recording that is safe to share.
//!
//! The rule is a keep list: only world, character-state, game and definition messages stay.
//! Login, chat, mail, friends, leagues, trading and reports are dropped without being looked at,
//! frames that introduce another player are dropped whole, and anything that still holds a name,
//! an email address or an id seen in the dropped parts is dropped too.
use crate::capfile::Datagram;
use dcuo_net::{cipher::Cipher, spawn, stream::Stream, wire};
use flate2::{write::GzEncoder, Compression};
use sha2::{Digest, Sha256};
use regex::bytes::{Regex, RegexBuilder};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{self, Write};
use std::net::SocketAddrV4;

pub const FORMAT: &str = "dcuo-recording 1";

const WORLD: u16 = 0x1003;
const STATE: u16 = 0x1005;
const GAME: u16 = 0x100e;
const MATCH: u16 = 0x102a;
const LOGIN: u16 = 0x1036;
const DEFINITIONS: u16 = 0x1063;

const LOGIN_REQUEST: u32 = 0x1036_0001;
const CREATE_REQUEST: u32 = 0x1036_0007;
const PLAY_REQUEST: u32 = 0x1036_0017;
const OWN_CHARACTER: u32 = 0x1005_0003;
const GAME_CONNECT: u32 = 0x100e_0002;
const NAME_REPLY: u32 = 0x100e_0111;
const MOVEMENT: u32 = 0x1005_0001;
const CAST: u32 = 0x100e_000f;

/// Game messages about people rather than the world (inclusive ranges).
const SOCIAL: [(u32, u32); 14] = [
    (0x100e_0002, 0x100e_0004), // connecting, with the session id
    (0x100e_0072, 0x100e_0073), // inspecting a player
    (0x100e_0088, 0x100e_0096), // groups
    (0x100e_00b6, 0x100e_00ba), // renaming
    (0x100e_0112, 0x100e_0124), // trading
    (0x100e_0166, 0x100e_0167), // returning to login
    (0x100e_016c, 0x100e_016c), // "NAME completed a feat"
    (0x100e_017a, 0x100e_0184), // invitations and duels
    (0x100e_01ae, 0x100e_01b4), // bases and league halls
    (0x100e_01cd, 0x100e_01ce), // league halls
    (0x100e_01db, 0x100e_01dc), // armory names
    (0x100e_01f3, 0x100e_01f4), // reserving a name
    (0x102a_0017, 0x102a_0017), // your place in a queue, with your name
    (0x102a_0019, 0x102a_0032), // match groups, challenges and votes
];

/// Game messages from here on got other numbers on December 1, 2026.
const RENUMBERED: u32 = 0x100e_0257;

/// How a version of the game numbers its messages. The lists above only mean something for these two.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Numbering {
    October,
    December,
}

impl Numbering {
    /// Looks at which message numbers the game program knows. `None` for a version with others.
    pub fn of(exe: &[u8]) -> Option<Self> {
        // Every message has a function that only returns its number: mov eax, number; ret.
        let numbers: BTreeSet<u32> = exe.windows(6).filter(|w| w[0] == 0xb8 && w[4] == 0x10 && w[5] == 0xc3)
            .map(|w| u32::from_le_bytes([w[1], w[2], w[3], w[4]])).collect();
        let family = |f: u16| {
            let mut of = numbers.range((f as u32) << 16..=(f as u32) << 16 | 0xffff);
            (of.clone().count(), of.next_back().map_or(0, |n| n & 0xffff))
        };
        if [WORLD, STATE, MATCH, LOGIN, DEFINITIONS].map(family) != [(17, 0x12), (4, 5), (52, 0x37), (45, 0x33), (2, 1)] {
            return None;
        }
        match family(GAME) {
            (589, 0x269) => Some(Self::October),
            (618, 0x28d) => Some(Self::December),
            _ => None,
        }
    }

    /// Whether anyone has worked out what this message is. December added some in the middle and at the end.
    fn knows(self, kind: u32) -> bool {
        let known: &[(u32, u32)] = match self {
            Self::October => &[(RENUMBERED, 0x100e_0269)],
            Self::December => &[(0x100e_0263, 0x100e_0268), (0x100e_026b, 0x100e_0277)],
        };
        kind >> 16 != GAME as u32 || kind < RENUMBERED || known.iter().any(|(a, b)| (*a..=*b).contains(&kind))
    }
}

pub struct Message {
    pub time: f64,
    pub flow: u8,
    pub outgoing: bool,
    pub data: Vec<u8>,
}

#[derive(Default)]
pub struct Cleaned {
    pub messages: Vec<Message>,
    /// Why messages were dropped, and how many.
    pub dropped: BTreeMap<&'static str, usize>,
    /// Whether the recording showed which character is the player's own.
    pub knows_player: bool,
}

struct Flow {
    client: SocketAddrV4,
    code: Option<[u8; 4]>,
    streams: [Stream; 2],
    login: bool,
    messages: Vec<(f64, bool, Vec<u8>)>,
    undecodable: usize,
}

/// Collects packets as they are read, then cleans them all together.
pub struct Cleaner {
    cipher: Cipher,
    numbering: Numbering,
    flows: HashMap<(SocketAddrV4, SocketAddrV4), Flow>,
}

pub fn is_connect(data: &[u8]) -> bool {
    data.len() >= 15 && data.len() < 200
        && wire::be16(data, 0) == Some(wire::CONNECT)
        && wire::be32(data, 2) == Some(wire::VERSION)
        && wire::be32(data, 10) == Some(wire::MAX_RAW)
}

impl Cleaner {
    pub fn new(cipher: Cipher, numbering: Numbering) -> Self {
        Self { cipher, numbering, flows: HashMap::new() }
    }

    pub fn packet(&mut self, d: Datagram) {
        // Every packet of this protocol starts with a zero byte and a small packet type.
        if d.data.len() < 4 || d.data[0] != 0 || d.data[1] > 0x1f {
            return;
        }
        let key = if d.from < d.to { (d.from, d.to) } else { (d.to, d.from) };
        let connect = is_connect(&d.data);
        let flow = self.flows.entry(key).or_insert_with(|| Flow {
            client: if connect || d.from.ip().is_private() { d.from } else { d.to },
            code: None,
            streams: [Stream::mid_session(), Stream::mid_session()],
            login: (7775..=7778).contains(&d.from.port()) || (7775..=7778).contains(&d.to.port()),
            messages: Vec::new(),
            undecodable: 0,
        });
        let outgoing = d.from == flow.client;
        let mut whole = Vec::new();
        for p in wire::packets(&d.data) {
            if outgoing && is_connect(p) && p.get(6..10) != flow.code.as_ref().map(|c| &c[..]) {
                flow.code = p[6..10].try_into().ok();
                flow.streams = [Stream::from_start(), Stream::from_start()];
            }
            flow.streams[outgoing as usize].feed(d.time, p, &mut whole);
        }
        for (time, message) in whole {
            match self.cipher.open(&message).filter(|m| m.len() >= 4 && m[0] == 0x10) {
                Some(plain) => {
                    // A login message inside a game connection is dropped by itself, not the whole connection.
                    flow.login |= wire::be32(&plain, 0) == Some(LOGIN_REQUEST);
                    flow.messages.push((time, outgoing, plain));
                }
                None => flow.undecodable += 1,
            }
        }
    }

    pub fn finish(self) -> Cleaned {
        let mut out = Cleaned::default();
        let mut flows: Vec<Flow> = self.flows.into_values()
            .filter(|f| f.messages.len() > f.undecodable).collect();
        flows.sort_by(|a, b| a.messages[0].0.total_cmp(&b.messages[0].0));
        let private = Private::learn(&flows, self.numbering);
        for (id, flow) in flows.into_iter().enumerate() {
            for (time, outgoing, data) in flow.messages {
                match private.reason(flow.login, outgoing, &data) {
                    Some(reason) => *out.dropped.entry(reason).or_default() += 1,
                    None => out.messages.push(Message { time, flow: id.min(255) as u8, outgoing, data }),
                }
            }
        }
        out.messages.sort_by(|a, b| a.time.total_cmp(&b.time));
        out.knows_player = private.knows_player;
        out
    }
}

/// Short fingerprint of the game version a recording was made with.
pub fn build_id(exe: &[u8]) -> String {
    Sha256::digest(exe).iter().take(6).map(|b| format!("{b:02x}")).collect()
}

/// What must not leave the computer: exact values learned from the dropped parts, and general patterns.
struct Private {
    numbering: Numbering,
    values: Option<Regex>,
    patterns: Regex,
    /// Whether the recording showed who was playing. It doesn't when it started in the middle of a session.
    knows_player: bool,
}

impl Private {
    fn learn(flows: &[Flow], numbering: Numbering) -> Self {
        let mut found = BTreeSet::new();
        let mut knows_player = false;
        for flow in flows {
            for (_, _, m) in &flow.messages {
                match wire::be32(m, 0) {
                    // The session id sits at a fixed place; the ticket and Steam id are caught as text.
                    Some(LOGIN_REQUEST) => {
                        found.extend(m.get(10..26).map(<[u8]>::to_vec));
                        found.extend(text(&m[4..], 8));
                    }
                    Some(GAME_CONNECT) => found.extend(text(&m[4..], 8)),
                    Some(PLAY_REQUEST | CREATE_REQUEST) => {
                        knows_player = true;
                        found.extend(fields(&m[4..], 3));
                    }
                    Some(NAME_REPLY) if names_a_character(m) => found.extend(fields(&m[4..], 3)),
                    // The character's own name is near the start of its sheet.
                    Some(OWN_CHARACTER) => {
                        for body in spawn::views(m).iter().skip(1) {
                            found.extend(fields(&body[..body.len().min(512)], 4));
                        }
                    }
                    _ => {}
                }
                for parts in spawn::spawns(m).into_iter().flatten() {
                    if let Some((_, data)) = parts.iter().find(|(id, _)| *id == spawn::PLAYER_COMPONENT) {
                        found.extend(fields(data, 4));
                        found.extend(spawn::display_name(&parts).map(<[u8]>::to_vec));
                    }
                }
            }
        }
        let list: Vec<String> = found.iter().filter(|v| v.iter().any(|b| *b != 0)).map(|v| literal(v)).collect();
        let build = |p: &str| RegexBuilder::new(p).unicode(false).case_insensitive(true).size_limit(64 << 20).build();
        Self {
            numbering,
            values: (!list.is_empty()).then(|| build(&list.join("|")).expect("escaped values always compile")),
            // Email addresses, Steam ids and network addresses.
            patterns: build(r"[a-z0-9._%+-]{2,}@[a-z0-9-]+\.[a-z]{2,}|7656119[0-9]{10}|\b[0-9]{1,3}\.[0-9]{1,3}\.[0-9]{1,3}\.[0-9]{1,3}\b")
                .expect("fixed pattern"),
            knows_player,
        }
    }

    fn reason(&self, login: bool, outgoing: bool, m: &[u8]) -> Option<&'static str> {
        let (family, kind) = (wire::be16(m, 0)?, wire::be32(m, 0)?);
        if login || family == LOGIN {
            return Some("login and account");
        }
        if ![WORLD, STATE, GAME, MATCH, DEFINITIONS].contains(&family) {
            return Some("chat, mail, friends, leagues and reports");
        }
        if !self.numbering.knows(kind) {
            return Some("messages this patch added, to be safe");
        }
        if kind == OWN_CHARACTER {
            return Some("your character sheet");
        }
        if SOCIAL.iter().any(|(a, b)| (*a..=*b).contains(&kind)) || kind == NAME_REPLY && names_a_character(m) {
            return Some("groups, trades and other player business");
        }
        if family == WORLD && spawn::spawns(m).iter().any(|s| match s {
            Some(parts) => parts.iter().any(|(id, _)| *id == spawn::PLAYER_COMPONENT),
            None => true, // couldn't be read, so it can't be shown to be safe
        }) {
            return Some("other players appearing");
        }
        // Match lists carry the player's own name, which can only be looked for when it is known.
        if family == MATCH && !self.knows_player {
            return Some("match lists that may hold your name");
        }
        // Outgoing text can be something the player typed. Movement and casts are plain numbers.
        if outgoing && ![DEFINITIONS, WORLD].contains(&family) && ![MOVEMENT, CAST].contains(&kind) && !text(&m[4..], 5).is_empty() {
            return Some("text you sent");
        }
        spawn::views(m).iter()
            .any(|v| self.patterns.is_match(v) || self.values.as_ref().is_some_and(|r| r.is_match(v)))
            .then_some("held a name, email or id")
    }
}

/// A name reply for one character, not for a type of enemy: the last field is empty, the one before is not.
fn names_a_character(m: &[u8]) -> bool {
    m.len() >= 12 && m[m.len() - 4..] == [0xff; 4] && m[m.len() - 8..m.len() - 4] != [0xff; 4]
}

/// Matches a value as plain text or as two-byte text.
fn literal(value: &[u8]) -> String {
    let hex = |bytes: &mut dyn Iterator<Item = u8>| bytes.map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!(r"\x{b:02x}") }).collect::<String>();
    let wide = hex(&mut value.iter().flat_map(|b| [*b, 0]));
    format!("{}|{wide}", hex(&mut value.iter().copied()))
}

fn fields(data: &[u8], min: usize) -> impl Iterator<Item = Vec<u8>> + '_ {
    spawn::strings(data, min).into_iter().map(<[u8]>::to_vec)
}

/// Runs of at least `min` readable characters.
fn text(data: &[u8], min: usize) -> Vec<Vec<u8>> {
    data.split(|b| !(b.is_ascii_alphanumeric() || b" '-._".contains(b)))
        .map(<[u8]>::trim_ascii)
        .filter(|run| run.len() >= min && run.iter().filter(|b| b.is_ascii_alphabetic()).count() * 2 >= run.len() || run.len() >= 16)
        .map(<[u8]>::to_vec).collect()
}

impl Cleaned {
    pub fn seconds(&self) -> f64 {
        self.messages.last().map_or(0.0, |l| l.time - self.messages[0].time)
    }

    /// Writes the shareable file: gzip of a header line, then one record per message
    /// (u32 milliseconds since the start, u8 connection, u8 outgoing, u32 length, data; big-endian).
    pub fn write(&self, out: impl Write, build: &str) -> io::Result<()> {
        let mut gz = GzEncoder::new(out, Compression::best());
        writeln!(gz, "{FORMAT} build={build} recorder={}", env!("CARGO_PKG_VERSION"))?;
        let start = self.messages.first().map_or(0.0, |m| m.time);
        for m in &self.messages {
            gz.write_all(&(((m.time - start) * 1000.0) as u32).to_be_bytes())?;
            gz.write_all(&[m.flow, m.outgoing as u8])?;
            gz.write_all(&(m.data.len() as u32).to_be_bytes())?;
            gz.write_all(&m.data)?;
        }
        gz.finish()?.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &[u8; 32] = b"0123456789abcdefghijklmnopqrstuv";

    /// Feeds messages through real packets: (server port, outgoing, plain message).
    fn run(messages: &[(u16, bool, &[u8])]) -> Cleaned {
        run_as(Numbering::October, messages)
    }

    fn run_as(numbering: Numbering, messages: &[(u16, bool, &[u8])]) -> Cleaned {
        let cipher = Cipher::new(KEY);
        let mut cleaner = Cleaner::new(Cipher::new(KEY), numbering);
        let client: SocketAddrV4 = "192.168.1.9:4000".parse().unwrap();
        let mut seq: HashMap<(u16, bool), u16> = HashMap::new();
        for (i, (port, outgoing, plain)) in messages.iter().enumerate() {
            let server = SocketAddrV4::new([64, 1, 2, 3].into(), *port);
            let mut send = |outgoing: bool, data: Vec<u8>| {
                let (from, to) = if outgoing { (client, server) } else { (server, client) };
                cleaner.packet(Datagram { time: i as f64, from, to, data });
            };
            if !seq.contains_key(&(*port, true)) {
                send(true, wire::connect(*port as u32, "x"));
                seq.extend([((*port, true), 0), ((*port, false), 0)]);
            }
            let n = seq.get_mut(&(*port, *outgoing)).unwrap();
            let mut p = [wire::RELIABLE.to_be_bytes(), n.to_be_bytes()].concat();
            let sealed = cipher.seal(plain);
            if sealed[0] == 0 {
                p.push(0);
            }
            p.extend(sealed);
            *n += 1;
            send(*outgoing, p);
        }
        cleaner.finish()
    }

    fn message(kind: u32, body: &[u8]) -> Vec<u8> {
        [&kind.to_be_bytes()[..], body].concat()
    }

    #[test]
    fn private_things_never_come_out() {
        let login = message(LOGIN_REQUEST, b"\x87\x4f\0\0\x02\x10SESSIONID1234567STEAM");
        let play = message(PLAY_REQUEST, b"A\x1bNight Heron7\0");
        let kept = message(0x100e_00aa, b"Defeat the soldiers");
        let kept_out = message(MOVEMENT, b"numbers only");
        let cases = [
            (7777, true, login), (7777, true, play),
            (9000, true, message(GAME_CONNECT, b"SESSIONID1234567")),
            (9000, false, kept.clone()),
            (9000, true, kept_out.clone()),
            (9000, false, message(0x1054_0005, b"hello from chat")),
            (9000, false, message(0x104d_0004, b"league roster")),
            (9000, false, message(0x100e_00ab, b"Night Heron wins")),
            (9000, false, message(0x100e_00ab, b"N\0i\0g\0h\0t\0 \0H\0e\0r\0o\0n\0")),
            (9000, false, message(0x100e_00ab, b"write to me@example.com")),
            (9000, false, message(0x100e_00ab, b"id 76561198000000001")),
            (9000, false, message(0x100e_00ab, b"..SESSIONID1234567..")),
            (9000, true, message(0x100e_0099, b"typed words")),
            (9000, false, message(0x100e_0113, b"trade")),
        ];
        let input: Vec<(u16, bool, &[u8])> = cases.iter().map(|(p, o, m)| (*p, *o, &m[..])).collect();
        let clean = run(&input);
        let left: Vec<&Vec<u8>> = clean.messages.iter().map(|m| &m.data).collect();
        assert_eq!(left, [&kept, &kept_out]);
        assert_eq!(clean.dropped.values().sum::<usize>(), cases.len() - 2);
    }

    /// Every message number, with a body that gives nothing away by itself: only its number can get it dropped.
    #[test]
    fn numbers_nobody_knows_are_dropped() {
        for (numbering, unknown) in [
            (Numbering::October, vec![0x026a..=0x02ff]),
            (Numbering::December, vec![0x0257..=0x0262, 0x0269..=0x026a, 0x0278..=0x02ff]),
        ] {
            let all: Vec<Vec<u8>> = (0x0250..=0x02ffu32).map(|n| message(0x100e_0000 | n, b"\0\x01Someone Else\0")).collect();
            let clean = run_as(numbering, &all.iter().map(|m| (9000, false, &m[..])).collect::<Vec<_>>());
            let kept: Vec<u32> = clean.messages.iter().map(|m| wire::be32(&m.data, 0).unwrap() & 0xffff).collect();
            let expected: Vec<u32> = (0x0250..=0x02ff).filter(|n| !unknown.iter().any(|r| r.contains(n))).collect();
            assert_eq!(kept, expected, "{numbering:?}");
        }
    }

    #[test]
    fn private_things_never_come_out_of_a_december_recording() {
        let play = message(PLAY_REQUEST, b"A\x1bNight Heron7\0");
        let join = message(0x100e_0005, b"\x11\x12\0\0\0\0\0\0\0\0\x021.");
        let talk = message(0x100e_026c, b"Superman: Brainiac is here.");
        let cases = [
            (7777, true, message(LOGIN_REQUEST, b"\x87\x4f\0\0\x02\x10SESSIONID1234567STEAM")), (7777, true, play),
            (9000, true, message(GAME_CONNECT, b"SESSIONID1234567")),
            (9000, false, join.clone()), (9000, false, talk.clone()),
            // The longer join answer with the session id or the name in its new part.
            (9000, false, message(0x100e_0005, b"\x11\x12\0\0\0\0\0\0\0\0\x10SESSIONID1234567")),
            (9000, false, message(0x100e_0005, b"\x11\x12\0\0\0\0\0\0\0\0N\0i\0g\0h\0t\0 \0H\0e\0r\0o\0n\0")),
            (9000, false, message(0x100e_026c, b"Superman: Well done, Night Heron.")),
            (9000, false, message(0x100e_025e, b"numbers October used for talking")),
            (9000, true, message(0x100e_026e, b"typed words")),
            (9000, false, message(0x100e_0280, b"nobody knows")),
            (9000, false, message(0x100e_0113, b"trade")),
        ];
        let clean = run_as(Numbering::December, &cases.iter().map(|(p, o, m)| (*p, *o, &m[..])).collect::<Vec<_>>());
        assert_eq!(clean.messages.iter().map(|m| &m.data).collect::<Vec<_>>(), [&join, &talk]);
    }

    #[test]
    fn a_game_with_other_messages_is_not_guessed_at() {
        // One function for each number, in the amounts a version has.
        let program = |game: u32, last: u32| {
            let mut out = Vec::new();
            for (family, count, last) in [(WORLD, 17, 0x12), (STATE, 4, 5), (MATCH, 52, 0x37), (LOGIN, 45, 0x33), (DEFINITIONS, 2, 1), (GAME, game, last)] {
                for n in (0..count - 1).chain([last]) {
                    out.extend([0xb8].into_iter().chain(((family as u32) << 16 | n).to_le_bytes()).chain([0xc3, 0xcc]));
                }
            }
            out
        };
        assert_eq!(Numbering::of(&program(589, 0x269)), Some(Numbering::October));
        assert_eq!(Numbering::of(&program(618, 0x28d)), Some(Numbering::December));
        assert_eq!(Numbering::of(&program(619, 0x28e)), None);
        assert_eq!(Numbering::of(b"not a game"), None);
    }

    /// Started in the middle of a session, a recording never shows the player's name, so it can't be searched for.
    #[test]
    fn a_name_that_was_never_learned_does_not_slip_through() {
        let kept = message(0x100e_00aa, b"Defeat the soldiers");
        let clean = run(&[
            (9000, false, &kept),
            (9000, false, &message(0x100e_016c, b"Night Heron completed a feat")),
            (9000, false, &message(0x102a_0017, b"Night Heron")),
            (9000, false, &message(0x102a_0004, b"Night Heron, Gorilla Grodd's Lab")),
        ]);
        assert_eq!(clean.messages.iter().map(|m| &m.data).collect::<Vec<_>>(), [&kept]);
    }

    #[test]
    fn a_login_message_does_not_cost_the_whole_connection() {
        let (kept, stray) = (message(0x100e_00aa, b"Defeat the soldiers"), message(0x1036_001f, b"goodbye"));
        let clean = run(&[(9000, false, &kept), (9000, false, &stray), (9000, false, &kept)]);
        assert_eq!(clean.messages.len(), 2);
    }

    #[test]
    fn other_traffic_is_ignored() {
        let mut cleaner = Cleaner::new(Cipher::new(KEY), Numbering::October);
        for i in 0..50u8 {
            cleaner.packet(Datagram {
                time: 0.0,
                from: "192.168.1.9:4000".parse().unwrap(),
                to: "8.8.8.8:443".parse().unwrap(),
                data: vec![0, 9, 0, i, 1, 2, 3, 4],
            });
        }
        assert!(cleaner.finish().messages.is_empty());
    }
}
