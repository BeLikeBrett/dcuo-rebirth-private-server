//! Holding the use button, answered the way the official server does it (`holds.json`, from recordings). You turn to
//! the person or thing. The ring around its icon runs from one tick of the area's clock to another, and the camera
//! moves in for as long. When the ring is full the use is done: the icon goes, a person turns to you and speaks, and
//! only then it counts for the mission. Walk away and it is broken off. The game server answers the request (`Main`),
//! the area's server sends what happens to the target; the `holds` table is how the second learns about it.
//! Everything else here answers what the game asks about people: names, subtitles, factions.
use crate::codec::{Read, Write};
use crate::conn::Conn;
use crate::store::Store;
use crate::wire;
use crate::zone::{self, Use};
use crate::{avatar, clock, data};
use rusqlite::params;
use serde::Deserialize;
use std::collections::HashMap;
use std::rc::Rc;

pub const DONE: u32 = 0x100e_00e6;
/// -1 in the short form: it is over.
const FINISHED: u8 = 0x61;
/// Seconds for what is in no recording: the usual one-second ring.
const UNKNOWN: f64 = 1.12;
/// Metres.
const SAME_PLACE: f64 = 1.0;
const WALKED_AWAY: f64 = 1.5;
/// The part of somebody that holds where it moves and looks.
pub const LOOK: i32 = 2;
pub const TABLE: (&str, &str) = ("holds", "(slot INTEGER PRIMARY KEY, target TEXT NOT NULL, at REAL NOT NULL, broken REAL)");

#[derive(Clone, Deserialize)]
pub struct Step {
    /// Seconds after the button went down.
    pub at: f64,
    pub commands: Vec<String>,
}

#[derive(Clone, Deserialize)]
pub struct Hold {
    pub map: String,
    #[serde(default)]
    pub who: String,
    pub at: [f64; 3],
    pub key: Option<u64>,
    /// Seconds until the ring is full.
    pub hold: f64,
    /// The same in ticks of the area's clock.
    pub ticks: i64,
    #[serde(default)]
    pub camera: Option<String>,
    #[serde(default)]
    pub camera_stop: Option<String>,
    /// What the area's server sends, step by step.
    pub zone: Vec<Step>,
    /// The stage of the ship's objectives this talk leads to, and seconds until it does.
    #[serde(default)]
    pub stage: Option<i64>,
    #[serde(default)]
    pub stage_at: f64,
}

world! {
    static HOLDS: Vec<Hold> = "holds.json";
    static SUBTITLES: HashMap<String, String> = "voice-subtitles.json";
    static NAMES: HashMap<String, String> = "entity-names.json";
    static WELCOME: serde_json::Map<String, serde_json::Value> = "welcome.json";
    static FIXED: HashMap<String, String> = "fixed-answers.json";
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.iter().zip(b).map(|(a, b)| (a - b) * (a - b)).sum::<f64>().sqrt()
}

/// The holds of one map by who or what is used. In our copy of an instance everything has a new number, so with
/// `people` (number, where it stands) a hold belongs to whatever stands where the recorded one stood.
pub fn load(people: &[(u64, [f64; 3])], map: &[u8]) -> HashMap<u64, Hold> {
    let mut out = HashMap::new();
    for hold in HOLDS.iter().filter(|hold| hold.map.as_bytes() == map) {
        let near = people.iter().filter(|person| distance(person.1, hold.at) < SAME_PLACE).min_by(|a, b| distance(a.1, hold.at).total_cmp(&distance(b.1, hold.at)));
        let key = near.map(|person| person.0);
        out.insert(key.or(hold.key).unwrap_or(0), Hold { key, ..hold.clone() });
    }
    out
}

pub fn find(table: &HashMap<u64, Hold>, target: u64) -> Option<&Hold> {
    table.get(&target).or_else(|| table.get(&(target & 0xffff_ffff)))
}

fn key_hex(key: u64) -> String {
    let mut out = Vec::new();
    out.key(key);
    hex(&out)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A recorded message with this player, this target and this moment in the gaps. `{u-5}` and `{s+90}`: ticks from
/// now, as four bytes and in the short form.
pub fn fill(template: &str, target: u64, player: u64, tick: i64, ticks: i64) -> Vec<u8> {
    let short = |value: i64| {
        let mut out = Vec::new();
        out.signed(value.max(0) as i32);
        hex(&out)
    };
    let (mut text, mut rest) = (String::new(), template);
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}') else { break };
        let name = &rest[open + 1..open + close];
        text.push_str(&rest[..open]);
        text.push_str(&match name {
            "target" => key_hex(target),
            "player" => key_hex(player),
            "start" => format!("{:08x}", tick as u32),
            "full" => format!("{:08x}", (tick + ticks) as u32),
            "tick" => short(tick),
            _ => match (name.as_bytes().first(), name.get(1..).and_then(|n| n.parse::<i64>().ok())) {
                (Some(b'u'), Some(n)) => format!("{:08x}", (tick + n).max(0) as u32),
                (Some(b's'), Some(n)) => short(tick + n),
                _ => String::new(),
            },
        });
        rest = &rest[open + close + 1..];
    }
    text.push_str(rest);
    let mut out = data::hex(&text);
    if template.contains("{s") {
        // Clocks in the short form have no fixed size, and a change says how long it is.
        let mut target_bytes = Vec::new();
        target_bytes.key(target);
        let from = 4 + target_bytes.len();
        let mut r = Read::new(out.get(from..).unwrap_or_default());
        if r.unsigned().is_some() {
            let at = out.len() - r.rest().len();
            if out.len() >= at + 4 {
                let size = (out.len() - at - 4) as u32;
                out[at..at + 4].copy_from_slice(&size.to_be_bytes());
            }
        }
    }
    out
}

/// The use is over.
pub fn done(target: u64, player: u64) -> Vec<u8> {
    let mut out = DONE.to_be_bytes().to_vec();
    out.key(target).key(player).raw(&[FINISHED, 0, 0, 0, 0]);
    out
}

/// A number as the two bytes the game keeps directions in.
pub fn half(value: f64) -> u16 {
    let sign = if value.is_sign_negative() { 0x8000 } else { 0 };
    let size = value.abs();
    if size == 0. {
        return sign;
    }
    let exponent = ((size.to_bits() >> 52) & 0x7ff) as i32 - 1023;
    if exponent < -14 {
        return sign | (size * f64::from(1u32 << 24)).round_ties_even() as u16;
    }
    let (mut exponent, mut digits) = (exponent, (size * 2f64.powi(10 - exponent)).round_ties_even() as u32);
    if digits == 2048 {
        (exponent, digits) = (exponent + 1, 1024);
    }
    sign | ((exponent + 15) as u16) << 10 | (digits - 1024) as u16
}

/// Look from one place towards another.
pub fn facing(place: [f64; 3], target: [f64; 3], tick: u32) -> Vec<u8> {
    let way = [target[0] - place[0], target[1] - place[1]];
    let length = match way[0].hypot(way[1]) {
        0. => 1.,
        length => length,
    };
    let mut out = vec![2, 13];
    for part in [way[0] / length, way[1] / length, 0.] {
        out.extend_from_slice(&half(part).to_be_bytes());
    }
    out.push(17);
    out.signed(tick as i32);
    out
}

/// Where the hero stands.
pub fn standing(store: &Store) -> Option<[f64; 3]> {
    store.location().map(|location| location.at.map(|bits| f64::from(f32::from_bits(bits))))
}

enum Due {
    Send(Vec<u8>),
    /// The ring is full.
    Finished(Option<Hold>),
    /// The talk leads to the next stage of the ship's objectives.
    Advance(i64, String),
}

/// The game server's side, one per map with a scene.
pub struct Main {
    store: Rc<Store>,
    table: HashMap<u64, Hold>,
    waiting: Vec<(f64, Due)>,
    /// (where you stood, the target, when it is done)
    began: Option<(Option<[f64; 3]>, u64, f64)>,
}

impl Main {
    pub fn new(store: Rc<Store>, map: &[u8], people: &[(u64, [f64; 3])]) -> Self {
        Self::with(store, load(people, map))
    }

    /// With a table that is ready: a map whose holds go by who is used, not by where it was recorded.
    pub fn with(store: Rc<Store>, table: HashMap<u64, Hold>) -> Self {
        store.tables(&[TABLE]);
        Self { store, table, waiting: Vec::new(), began: None }
    }

    /// Drops what was still to come, when the story of the map starts over.
    pub fn clear(&mut self) {
        self.waiting.clear();
    }

    fn player(&self) -> u64 {
        avatar::key(&self.store.character(2))
    }

    /// The use button on this map. What to send right away.
    pub fn request(&mut self, message: &[u8], conn: &Conn) -> Vec<Vec<u8>> {
        let Some(target) = wire::open::<Use>(zone::USE, message).map(|used| used.who.0) else { return Vec::new() };
        let (now, player, you) = (clock::now(), self.player(), standing(&self.store));
        let hold = find(&self.table, target).cloned();
        let until = now + hold.as_ref().map_or(UNKNOWN, |hold| hold.hold);
        self.began = Some((you, target, until));
        // A new hold replaces the last one.
        self.waiting = vec![(until, Due::Send(done(target, player))), (until, Due::Finished(hold.clone()))];
        let Some(hold) = hold else {
            eprintln!("    interact: nothing we know, target {target:#x}");
            return Vec::new();
        };
        eprintln!("    interact: {}", if hold.who.is_empty() { format!("{:?}", hold.at) } else { hold.who.clone() });
        self.store.run("INSERT OR REPLACE INTO holds VALUES (?,?,?,NULL)", params![self.store.slot(), format!("{target:x}"), now]);
        if let Some(stage) = hold.stage {
            self.waiting.push((now + hold.stage_at, Due::Advance(stage, hold.who.clone())));
        }
        let Some(camera) = hold.camera.as_ref().filter(|camera| !camera.is_empty()) else { return Vec::new() };
        self.waiting.insert(1, (until, Due::Send(fill(hold.camera_stop.as_deref().unwrap_or_default(), target, player, 0, 0))));
        let mut out = Vec::new();
        if let (Some(you), Some(tick)) = (you, conn.input_tick) {
            out.push(avatar::change(player, LOOK, facing(you, hold.at, tick)));
        }
        out.push(fill(camera, target, player, 0, 0));
        out
    }

    /// What is due now, and the holds whose ring got full (nothing inside for what we don't know).
    pub fn tick(&mut self) -> (Vec<Vec<u8>>, Vec<Option<Hold>>) {
        let now = clock::now();
        if let Some((Some(stood), target, until)) = self.began {
            if now < until && standing(&self.store).is_some_and(|you| distance(you, stood) > WALKED_AWAY) {
                return (self.break_off(now, target), Vec::new());
            }
        }
        let (due, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.waiting).into_iter().partition(|(at, _)| *at <= now);
        self.waiting = waiting;
        let (mut out, mut full) = (Vec::new(), Vec::new());
        for (_, what) in due {
            match what {
                Due::Send(message) => out.push(message),
                Due::Finished(hold) => full.push(hold),
                Due::Advance(stage, who) => {
                    if self.store.stage() == stage - 1 {
                        self.store.set_stage(stage);
                        eprintln!("    talked to {who}: objective stage {stage}");
                    }
                }
            }
        }
        (out, full)
    }

    fn break_off(&mut self, now: f64, target: u64) -> Vec<Vec<u8>> {
        (self.began, self.waiting) = (None, Vec::new());
        self.store.run("UPDATE holds SET broken=? WHERE slot=?", params![now, self.store.slot()]);
        eprintln!("    walked away: interaction broken off");
        let player = self.player();
        let stop = find(&self.table, target).filter(|hold| hold.camera.as_ref().is_some_and(|camera| !camera.is_empty())).and_then(|hold| hold.camera_stop.as_deref());
        std::iter::once(done(target, player)).chain(stop.map(|stop| fill(stop, target, player, 0, 0))).collect()
    }
}

// ---- what the game asks about people, and what everybody is told

pub const SUBTITLE: u32 = 0x100e_01f6;
pub const NAME: u32 = 0x100e_0111;
const LEAVE: u32 = 0x100e_0164;
const EVENTS: u32 = 0x100e_020b;
const CITY_MAP: u32 = 0x100e_0099;
/// The reason for leaving that means "to the character list".
const TO_CHARACTERS: u8 = 0x11;

/// The text under a voice line. The game asks for it by the name of the sound.
pub fn subtitle(request: &[u8]) -> Vec<Vec<u8>> {
    let mut r = Read::new(request.get(4..).unwrap_or_default());
    let Some(sound) = r.text() else { return Vec::new() };
    let sound: String = sound.iter().map(|byte| *byte as char).collect();
    SUBTITLES.get(&sound).map(|answer| data::hex(answer)).into_iter().collect()
}

/// The name over somebody's head. The game asks with a number; no name is an answer too.
pub fn name(request: &[u8]) -> Vec<Vec<u8>> {
    let asked = &request[request.len().saturating_sub(4)..];
    vec![match NAMES.get(&hex(asked)) {
        Some(name) => [&NAME.to_be_bytes()[..], &data::hex(name)].concat(),
        None => [&NAME.to_be_bytes()[..], &[0, 0, 0x12, 0x10, 0], &[0xff; 4], asked].concat(),
    }]
}

/// What the official server tells everybody on arrival: access level, stat names, emotes, canned chat and so on.
pub fn welcome() -> Vec<Vec<u8>> {
    WELCOME.values().filter_map(|message| message.as_str()).map(data::hex).collect()
}

/// What everybody gets the same answer to: the factions, who is friend or foe, leaving, the events page, the city map.
pub fn fixed(conn: &mut Conn, request: &[u8]) -> Option<Vec<Vec<u8>>> {
    let kind = wire::kind(request);
    if kind == LEAVE {
        // Exit Game or Switch Character: yes, for the same reason. The goodbye ends the game, so only Exit Game gets it.
        let reason = *request.last()?;
        let yes = [&[0x10, 0x0e, 0x01, 0x65, 0, 0, 0, 0][..], &[reason]].concat();
        return Some(std::iter::once(yes).chain((reason != TO_CHARACTERS).then(|| vec![0x10, 0x36, 0x00, 0x12])).collect());
    }
    let answer = data::hex(FIXED.get(&format!("{kind:08x}"))?);
    Some(match kind {
        // The headings, and no events of our own yet. Told once per login, like the official server.
        EVENTS if std::mem::replace(&mut conn.events_sent, true) => Vec::new(),
        EVENTS => vec![[&answer[..], &[0x10, 0x10], &(clock::now() as u64).to_be_bytes(), &[0x10]].concat()],
        // The city's named places end with the map, players, most players, the phase and a flag. Only recorded for Metropolis.
        CITY_MAP => {
            let here = &conn.location.as_ref()?.map;
            let end = answer.len().checked_sub(11)?;
            if end.checked_sub(here.len()).is_none_or(|from| &answer[from..end] != here) {
                return Some(Vec::new());
            }
            vec![[&answer[..end], &1u32.to_be_bytes(), &answer[answer.len() - 7..]].concat()]
        }
        _ => vec![answer],
    })
}
