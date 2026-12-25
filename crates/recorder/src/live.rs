//! What a recording has caught, in words a player knows, while it is still going on.
use crate::capfile::{self, Datagram};
use crate::clean::Talks;
use dcuo_net::{cipher::Cipher, spawn, wire};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

const LOGIN: u32 = 0x1036_0001;
/// The first thing a game says once a character is picked.
const ENTER: u32 = 0x100e_0002;
const CAST: u32 = 0x100e_000f;
const BEGIN_ZONE: u32 = 0x100e_0081;
const INTERACT: u32 = 0x100e_00e2;
const VOICE_LINE: u32 = 0x100e_01f7;
const TREASURE: u32 = 0x100e_0224;

/// The game's own names for the areas we know.
const AREAS: [(&str, &str); 3] = [
    ("PLAYROOMS/MPYR0334", "Brainiac's ship"),
    ("PLAYROOMS/MPYR0107", "Little Bohemia police station"),
    ("PLAYROOMS/MPYR0208", "Gorilla Grodd's Lab"),
];

/// How much of what there is.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Tally {
    /// Every area once, in the order they were visited: its file in the game, and its name.
    pub places: Vec<(String, String)>,
    /// The one the player is in.
    pub here: Option<String>,
    pub things: usize,
    pub powers: usize,
    pub talks: usize,
    pub loot: usize,
    pub lines: usize,
}

impl Tally {
    pub fn add(&mut self, outgoing: bool, message: &[u8]) {
        let Some(kind) = wire::be32(message, 0) else { return };
        match (kind, outgoing) {
            (CAST, true) => self.powers += 1,
            (INTERACT, true) => self.talks += 1,
            (VOICE_LINE, false) => self.lines += 1,
            (TREASURE, false) => self.loot += 1,
            (BEGIN_ZONE, false) => {
                if let Some(path) = area(message) {
                    let name = area_name(&path);
                    self.here = Some(name.clone());
                    if !self.places.iter().any(|(p, _)| *p == path) {
                        self.places.push((path, name));
                    }
                }
            }
            _ if kind >> 16 == 0x1003 && !outgoing => self.things += spawn::spawns(message).len(),
            _ => {}
        }
    }

    /// What to show, most telling first.
    pub fn counts(&self) -> [(&'static str, usize); 6] {
        [("Places", self.places.len()), ("NPCs, objects", self.things), ("Powers used", self.powers),
         ("Talks, doors", self.talks), ("Loot drops", self.loot), ("Voice lines", self.lines)]
    }
}

/// The map an area is made of, such as METROPOLIS/MMET101/MMET101.
fn area(message: &[u8]) -> Option<String> {
    let path = spawn::strings(&message[4..], 6).into_iter().find(|s| s.contains(&b'/'))?;
    path.iter().all(|b| b.is_ascii_alphanumeric() || b"/_-".contains(b)).then(|| String::from_utf8_lossy(path).into_owned())
}

fn area_name(path: &str) -> String {
    if let Some((_, name)) = AREAS.iter().find(|(p, _)| path.starts_with(p)) {
        return (*name).to_owned();
    }
    match path.split('/').next().unwrap_or_default() {
        "METROPOLIS" => "Metropolis",
        "GOTHAM" => "Gotham City",
        "STARLABS" => "S.T.A.R. Labs",
        "ARENA" => "an arena",
        "HEADQUARTERS" => "headquarters",
        "HIDEOUTS" => "a base",
        "ADVENTUREZONES" => "an open world zone",
        _ => "a mission",
    }.to_owned()
}

/// How far into the game the player is.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub enum Stage {
    #[default]
    Nothing,
    /// Logging in, or picking a character.
    Login,
    World,
}

/// Reads along with the file a recording is written to.
pub struct Live {
    talks: Talks,
    read: u64,
    waiting: Vec<u8>,
    pub tally: Tally,
    pub stage: Stage,
    /// Whether we saw the character enter the game.
    entered: bool,
    /// The game's messages, all together.
    pub messages: usize,
}

impl Live {
    pub fn new(cipher: Cipher) -> Self {
        Self { talks: Talks::new(cipher), read: 0, waiting: Vec::new(), tally: Tally::default(), stage: Stage::Nothing, entered: false, messages: 0 }
    }

    /// Takes in what has been added to the file since the last time.
    pub fn look(&mut self, file: &Path) -> io::Result<()> {
        let mut from = File::open(file)?;
        from.seek(SeekFrom::Start(self.read))?;
        self.read += from.read_to_end(&mut self.waiting)? as u64;
        // Our own files: a header of 24 bytes, then for each packet 16 bytes that end with its size, twice.
        let mut at = 0;
        if self.read == self.waiting.len() as u64 {
            if self.waiting.len() < 24 {
                (self.read, self.waiting) = (0, Vec::new());
                return Ok(());
            }
            at = 24;
        }
        while let Some(head) = self.waiting.get(at..at + 16) {
            let number = |n: usize| u32::from_le_bytes([head[n], head[n + 1], head[n + 2], head[n + 3]]);
            let Some(ip) = self.waiting.get(at + 16..at + 16 + number(8) as usize) else { break };
            let packet = capfile::udp_in_ip(ip, f64::from(number(0)) + f64::from(number(4)) / 1e6);
            at += 16 + number(8) as usize;
            if let Some(d) = packet {
                self.packet(&d);
            }
        }
        self.waiting.drain(..at);
        Ok(())
    }

    /// Whether the player was already in the game when the recording started, and still is.
    /// Areas are connections of their own, so then only those are caught.
    pub fn is_late(&self) -> bool {
        self.stage == Stage::World && !self.entered
    }

    fn packet(&mut self, d: &Datagram) {
        let (tally, messages) = (&mut self.tally, &mut self.messages);
        let (stage, entered) = (&mut self.stage, &mut self.entered);
        self.talks.packet(d, |_, _, outgoing, message| {
            let Some(m) = message else { return };
            *messages += 1;
            tally.add(outgoing, &m);
            // People and things, and everything about them, only come once a character is in an area.
            let now = if matches!(wire::be16(&m, 0), Some(0x1003 | 0x100e)) { Stage::World } else { Stage::Login };
            match wire::be32(&m, 0) {
                Some(ENTER) if outgoing => *entered = true,
                // They started over, as we asked.
                Some(LOGIN) if outgoing && !*entered => *stage = Stage::Login,
                _ => {}
            }
            *stage = now.max(*stage);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_who_was_in_the_game_already() {
        const KEY: &[u8; 32] = b"0123456789abcdefghijklmnopqrstuv";
        let cipher = Cipher::new(KEY);
        let mut live = Live::new(Cipher::new(KEY));
        let client: std::net::SocketAddrV4 = "192.168.1.9:4000".parse().unwrap();
        let mut says = |port: u16, kind: u32| {
            let to = std::net::SocketAddrV4::new([64, 1, 2, 3].into(), port);
            let sealed = cipher.seal(&[&kind.to_be_bytes()[..], b"words"].concat());
            let data = [&wire::RELIABLE.to_be_bytes()[..], &[0, 0], if sealed[0] == 0 { &[0] } else { &[] }, &sealed].concat();
            for data in [wire::connect(port.into(), "x"), data] {
                live.packet(&Datagram { time: 0.0, from: client, to, data });
            }
            (live.stage, live.is_late())
        };
        const AREA: u32 = 0x1003_0006;
        // In the game, walking into another area. Then they start over.
        assert_eq!(says(20900, AREA), (Stage::World, true));
        assert_eq!(says(7775, LOGIN), (Stage::Login, false));
        assert_eq!(says(20800, ENTER), (Stage::World, false));
        assert_eq!(says(20901, AREA), (Stage::World, false));
    }

    #[test]
    fn counts_what_a_player_knows() {
        let mut t = Tally::default();
        let zone = |path: &[u8]| [&BEGIN_ZONE.to_be_bytes()[..], &[0x20, path.len() as u8], path].concat();
        t.add(false, &zone(b"METROPOLIS/MMET101/MMET101"));
        t.add(false, &zone(b"PLAYROOMS/MPYR0208/MPYR0208"));
        t.add(false, &zone(b"METROPOLIS/MMET101/MMET101"));
        t.add(true, &CAST.to_be_bytes());
        t.add(false, &CAST.to_be_bytes());
        t.add(true, &INTERACT.to_be_bytes());
        t.add(false, b"\x10");
        assert_eq!((t.places.len(), t.powers, t.talks, t.here.as_deref()), (2, 1, 1, Some("Metropolis")));
        assert_eq!(t.places[1].1, "Gorilla Grodd's Lab");
        assert_eq!(area_name("GOTHAM/MGOT101/MGOT101"), "Gotham City");
    }
}
