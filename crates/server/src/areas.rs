//! The maps a hero can be sent to. Each is a recorded way in (`baked/areas.json`): what the official server said when a
//! player went there, with the address of our own area server and the hero's own place put in.
use crate::conn::Conn;
use crate::replay::{self, Scope};
use crate::store::{Location, Store};
use crate::wire::{self, Wire};
use crate::zone::{self, Begin, Zone};
use crate::{data, facing};
use serde::Deserialize;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Deserialize)]
struct AreaFile {
    map: String,
    #[serde(with = "data::hexed")]
    begin: Vec<u8>,
    zone: Option<String>,
    peer: Option<String>,
    port: u16,
    target: Option<u32>,
    scope: Option<usize>,
    capture: Option<String>,
    #[serde(default)]
    env: HashMap<String, String>,
}

#[derive(Deserialize)]
struct File {
    areas: Vec<AreaFile>,
    exits: Vec<(String, String, usize)>,
    accepts: Vec<(String, String, usize)>,
    has_avatar: bool,
    spawns: HashMap<String, [u32; 3]>,
    tutorial: String,
}

pub struct Area {
    pub map: Vec<u8>,
    pub begin: Begin,
    pub zone: Option<Zone>,
    /// The official area server it was recorded from.
    pub peer: Option<String>,
    /// Our area server for it.
    pub port: u16,
    /// Its number for the teleporter, when known.
    pub target: Option<u32>,
    pub scope: Option<Rc<Scope>>,
    pub capture: Option<String>,
    pub env: HashMap<String, String>,
    /// Where a hero starts when the recorded start is no place at all.
    pub spawn: Option<[u32; 3]>,
}

pub struct Areas {
    pub list: Vec<Area>,
    /// (map, the door or teleporter used, where it leads)
    exits: Vec<(Vec<u8>, Vec<u8>, usize)>,
    accepts: Vec<(Vec<u8>, usize)>,
    pub has_avatar: bool,
    tutorial: Vec<u8>,
    pub host: String,
}

fn bytes(text: &str) -> Vec<u8> {
    text.chars().map(|c| c as u8).collect()
}

impl Areas {
    pub fn load(host: &str) -> Self {
        let file: File = data::json("baked/areas.json");
        let mut scopes: HashMap<usize, Rc<Scope>> = HashMap::new();
        let list = file.areas.into_iter().map(|a| {
            let why = format!("The download is incomplete: the way into {} can't be read.", a.map);
            let begin = wire::open::<Begin>(zone::BEGIN, &a.begin).filter(|b| wire::message(zone::BEGIN, b) == a.begin).expect(&why);
            let zone = a.zone.as_deref().map(data::hex).map(|z| wire::open::<Zone>(zone::ZONE, &z).filter(|decoded| wire::message(zone::ZONE, decoded) == z).expect(&why));
            let scope = a.scope.map(|n| scopes.entry(n).or_insert_with(|| Rc::new(replay::load(&format!("baked/scope-{n}.bin.gz")).1)).clone());
            Area { spawn: file.spawns.get(&a.map).copied(), map: bytes(&a.map), begin, zone, peer: a.peer, port: a.port, target: a.target, scope, capture: a.capture, env: a.env }
        }).collect();
        Self {
            list, exits: file.exits.iter().map(|e| (bytes(&e.0), data::hex(&e.1), e.2)).collect(), accepts: file.accepts.iter().map(|a| (data::hex(&a.1), a.2)).collect(),
            has_avatar: file.has_avatar, tutorial: bytes(&file.tutorial), host: host.to_string(),
        }
    }

    pub fn by_map(&self, map: &[u8]) -> Option<usize> {
        self.list.iter().position(|a| a.map == map)
    }

    /// A map that can really be entered.
    pub fn open(&self, map: &[u8]) -> Option<usize> {
        self.by_map(map).filter(|&n| self.list[n].zone.is_some())
    }

    /// A game connects: the hero goes where it was, a new one to the tutorial or wherever new heroes start.
    pub fn connect(&self, store: &Store, conn: &mut Conn) {
        let saved = store.location();
        let wanted = match &saved {
            Some(location) => self.open(&location.map),
            None => match store.wants_tutorial() {
                Some(true) => self.open(&self.tutorial),
                Some(false) => None,
                None => Some(0),
            },
        };
        let (area, saved) = match wanted {
            Some(area) => (area, saved),
            None => {
                eprintln!("the hero's map is not in this download: it starts on the first one");
                (0, None)
            }
        };
        self.enter(store, conn, area, saved);
        conn.scope = self.list[0].scope.clone();
    }

    /// Puts the hero on a map: at `saved`, or where that map starts.
    pub fn enter(&self, store: &Store, conn: &mut Conn, area: usize, saved: Option<Location>) {
        let a = &self.list[area];
        (conn.area, conn.scope) = (Some(area), a.scope.clone());
        conn.visit += 1;
        // Every visit gets the answers recorded on the way into its map once more.
        conn.served.clear();
        let location = saved.unwrap_or_else(|| match a.spawn {
            Some(at) => Location { map: a.map.clone(), at, facing: facing::DEFAULT },
            None => Location { map: a.map.clone(), at: a.begin.start.at, facing: if facing::valid(a.begin.start.facing) { a.begin.start.facing } else { facing::DEFAULT } },
        });
        conn.ready = false;
        store.save_location(&location);
        conn.location = Some(location);
    }

    /// Sends the hero to another map. What was sent for the scene on this one is owed anew on the next.
    pub fn travel(&self, store: &Store, conn: &mut Conn, map: &[u8], saved: Option<Location>) -> Vec<Vec<u8>> {
        let Some(area) = self.open(map) else {
            eprintln!("{} is not loaded", String::from_utf8_lossy(map));
            return Vec::new();
        };
        conn.hero_sent = false;
        self.enter(store, conn, area, saved.filter(Location::valid));
        vec![wire::message(zone::BEGIN, &self.list[area].begin)]
    }

    /// The first table of door states recorded for an area.
    pub fn doors(&self, area: usize) -> Option<&Vec<u8>> {
        let scope = self.list[area].scope.as_ref()?;
        scope.kinds().flat_map(|kind| scope.times(kind)).flat_map(|(_, answers)| answers).find(|answer| wire::kind(answer) == zone::DOORS)
    }

    /// A door, teleporter or instance invitation that led somewhere when it was recorded.
    pub fn exit(&self, conn: &Conn, request: &[u8]) -> Option<usize> {
        let from = &self.list[conn.area?].map;
        let found = if wire::kind(request) == zone::ACCEPT_INSTANCE {
            if conn.queue_step != 3 {
                return None;
            }
            let mut leads = self.accepts.iter().filter(|a| a.0 == request).map(|a| a.1);
            let first = leads.next()?;
            leads.all(|other| other == first).then_some(first)?
        } else {
            // The same door, however the game happened to write its numbers.
            let same = |a: &[u8], b: &[u8]| match wire::kind(a) {
                zone::USE => wire::open::<zone::Use>(zone::USE, a).is_some_and(|x| Some(x) == wire::open(zone::USE, b)),
                _ => wire::open::<zone::Exit>(zone::EXIT, a).is_some_and(|x| Some(x) == wire::open(zone::EXIT, b)),
            };
            self.exits.iter().find(|e| &e.0 == from && same(&e.1, request))?.2
        };
        self.list[found].zone.as_ref().map(|_| found)
    }

    /// The rest of the way in: where our area server is, with the hero's own place and number.
    pub fn details(&self, conn: &Conn, hero: u64) -> Option<Vec<u8>> {
        let area = &self.list[conn.area.unwrap_or(0)];
        let mut zone = area.zone.clone()?;
        (zone.port, zone.host, zone.hero) = (area.port, self.host.as_bytes().to_vec(), wire::Key(hero));
        if let Some(location) = &conn.location {
            (zone.start.at, zone.start.facing) = (location.at, location.facing);
        }
        Some(wire::message(zone::ZONE, &zone))
    }

    /// The first step of the way in, with the hero's own place.
    pub fn begin(&self, conn: &Conn) -> Option<Vec<u8>> {
        let mut begin = self.list[conn.area?].begin.clone();
        let location = conn.location.as_ref()?;
        (begin.start.at, begin.start.facing) = (location.at, location.facing);
        Some(begin.bytes_as(zone::BEGIN))
    }
}

/// A message from its body.
pub trait AsMessage: Wire {
    fn bytes_as(&self, kind: u32) -> Vec<u8> {
        wire::message(kind, self)
    }
}
impl<T: Wire> AsMessage for T {}
