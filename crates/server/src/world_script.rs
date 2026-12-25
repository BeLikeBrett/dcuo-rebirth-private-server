//! The people and things of a map that this server moves itself, as `dcuo-world bake` wrote them down
//! (`baked/area-PORT.json.gz`), and what the player file keeps about them: where each one is, whether it is alive, how
//! far the story of the map has come. The area's server and the game server both read and write these tables; that is
//! how one learns what the other did.
use crate::story_script::Story;
use crate::codec::Read;
use crate::interest::Appear;
use crate::store::Store;
use rusqlite::params;
use serde::{Deserialize, Deserializer};
use std::collections::HashMap;

/// Health of what is never an enemy: allies of Superman's class, debris, swarm objects and very large pools.
const NEVER_HOSTILE: [i64; 6] = [48290, 1_000_000, 38308, 21803, 26, 2];
pub const ALIVE: i64 = 1;
pub const DEAD: i64 = 2;
pub const REMOVED: i64 = 3;

/// Numbers with a fraction are written as the bits of the float, so not one of them is lost on the way.
pub fn exact<'de, D: Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    u64::deserialize(d).map(f64::from_bits)
}

pub fn place<'de, D: Deserializer<'de>>(d: D) -> Result<[f64; 3], D::Error> {
    <[u64; 3]>::deserialize(d).map(|bits| bits.map(f64::from_bits))
}

pub fn place_or_none<'de, D: Deserializer<'de>>(d: D) -> Result<Option<[f64; 3]>, D::Error> {
    Option::<[u64; 3]>::deserialize(d).map(|bits| bits.map(|bits| bits.map(f64::from_bits)))
}

fn body<'de, D: Deserializer<'de>>(d: D) -> Result<Appear, D::Error> {
    let bytes = crate::data::hexed::deserialize(d)?;
    Appear::read(&mut Read::new(bytes.get(4..).unwrap_or_default())).ok_or_else(|| serde::de::Error::custom("somebody's body can't be read"))
}

/// Where somebody who walks in the story stands at the end of a step.
#[derive(Deserialize)]
pub struct Leg {
    pub step: i64,
    #[serde(deserialize_with = "place")]
    pub at: [f64; 3],
}

#[derive(Deserialize)]
pub struct Person {
    /// Its number in the player file.
    pub ordinal: i64,
    pub key: u64,
    #[serde(rename = "max")]
    pub maximum: i64,
    /// Where it starts.
    #[serde(rename = "at", deserialize_with = "place")]
    pub spawn: [f64; 3],
    /// Everything the game is told when it appears.
    #[serde(rename = "boot", deserialize_with = "body")]
    pub body: Appear,
    /// Its body takes this server's clock and the place it stands at now.
    pub moves: bool,
    /// The step of the story that brings it; -1: there from the start.
    pub step: i64,
    /// Something that can be broken: a crate, a coupling, a terminal.
    pub prop: bool,
    pub friendly: bool,
    pub path: Vec<Leg>,

    // ---- only in the open city
    #[serde(default)]
    pub kind: Option<u32>,
    /// None: a thing, on nobody's side.
    #[serde(default)]
    pub side: Option<u32>,
    /// Those who come back together.
    #[serde(default)]
    pub squad: u64,
    /// Seconds until its squad is back.
    #[serde(default, deserialize_with = "exact")]
    pub returns: f64,
    /// Fought heroes in a recording although on their side.
    #[serde(default)]
    pub fighter: bool,
    /// A thing a mission wants destroyed.
    #[serde(default)]
    pub target: bool,
}

impl Person {
    pub fn hostile(&self) -> bool {
        self.fights(self.friendly)
    }

    /// An enemy, if it is `friendly` or not: in the city that depends on the hero's side.
    pub fn fights(&self, friendly: bool) -> bool {
        !self.prop && !friendly && !NEVER_HOSTILE.contains(&self.maximum)
    }
}

/// A change to something placed on the map, due when the story reaches a step.
#[derive(Deserialize)]
pub struct Change {
    pub step: i64,
    pub ordinal: i64,
    pub part: i32,
    #[serde(with = "crate::data::hexed")]
    pub data: Vec<u8>,
}

/// A recorded change to a door, a lift or a person of an instance.
#[derive(Deserialize)]
pub struct Object {
    pub step: i64,
    pub key: u64,
    /// None: it is gone.
    pub part: Option<i32>,
    /// Where the recorded player stood when it happened.
    #[serde(deserialize_with = "place_or_none")]
    pub near: Option<[f64; 3]>,
    #[serde(with = "crate::data::hexed")]
    pub data: Vec<u8>,
}

#[derive(Deserialize)]
pub struct Step {
    #[serde(deserialize_with = "exact")]
    pub at: f64,
    pub commands: Vec<String>,
}

/// Holding the use button at somebody or something: what the area shows of it, moment by moment.
#[derive(Deserialize)]
pub struct Held {
    pub key: u64,
    #[serde(deserialize_with = "place")]
    pub at: [f64; 3],
    /// How long the ring takes to fill, in ticks of the area's clock.
    pub ticks: i64,
    /// A person, who turns to the hero afterwards.
    pub who: bool,
    /// What is sent when it goes down, if it has to be beaten before it can be used.
    pub down: Vec<String>,
    pub zone: Vec<Step>,
}

#[derive(Deserialize)]
pub struct Script {
    /// The first part of its tables' names.
    pub prefix: String,
    /// Metres from which those placed on the map come for the hero.
    #[serde(deserialize_with = "exact")]
    pub aggro: f64,
    /// The ground goes up and down.
    pub uneven: bool,
    /// Seconds a body lies.
    #[serde(deserialize_with = "exact")]
    pub lies: f64,
    pub people: Vec<Person>,
    /// The things that can be broken and are there from the start.
    props: Vec<i64>,
    /// The last half of a recorded number, and whose it is here.
    pub recorded: Vec<(u32, i64)>,
    pub changes: Vec<Change>,
    pub objects: Vec<Object>,
    pub holds: Vec<Held>,
    #[serde(skip)]
    by_ordinal: HashMap<i64, usize>,
}

impl Script {
    /// After reading: the list of who is who.
    pub fn ready(mut self) -> Self {
        self.by_ordinal = self.people.iter().enumerate().map(|(at, person)| (person.ordinal, at)).collect();
        self
    }

    pub fn person(&self, ordinal: i64) -> Option<&Person> {
        self.by_ordinal.get(&ordinal).map(|&at| &self.people[at])
    }

    pub fn props(&self) -> impl Iterator<Item = &Person> {
        self.props.iter().filter_map(|&ordinal| self.person(ordinal))
    }

    pub fn held(&self, target: u64) -> Option<&Held> {
        let find = |key| self.holds.iter().find(|hold| hold.key == key);
        find(target).or_else(|| find(target & 0xffff_ffff))
    }

    fn tables(&self) -> [(String, &'static str); 6] {
        let name = |table: &str| format!("{}_{table}", self.prefix);
        [
            (name("step"), "(slot INTEGER PRIMARY KEY, step INTEGER NOT NULL, entered REAL NOT NULL)"),
            (name("npc"), "(slot INTEGER NOT NULL, npc INTEGER NOT NULL, x REAL NOT NULL, y REAL NOT NULL, z REAL NOT NULL, state INTEGER NOT NULL, died REAL NOT NULL DEFAULT 0, PRIMARY KEY (slot, npc))"),
            (name("reward"), "(slot INTEGER NOT NULL, step INTEGER NOT NULL, PRIMARY KEY (slot, step))"),
            (name("interact"), "(slot INTEGER PRIMARY KEY, at REAL NOT NULL)"),
            // The furthest step whose hints were queued. Hints that come later wait in their own table.
            (name("guided"), "(slot INTEGER PRIMARY KEY, step INTEGER NOT NULL)"),
            (name("guidance_pending"), "(slot INTEGER NOT NULL, step INTEGER NOT NULL, line INTEGER NOT NULL, due REAL NOT NULL, wire BLOB NOT NULL, PRIMARY KEY (slot, step, line))"),
        ]
    }

    pub fn ensure(&self, store: &Store) {
        for (name, columns) in self.tables() {
            store.tables(&[(&name, columns)]);
        }
    }

    /// How far the story has come.
    pub fn step(&self, store: &Store) -> i64 {
        crate::scene::current_step(store, &self.prefix)
    }

    /// Everybody the player file knows of: (ordinal, where, state, when it died), in the file's order.
    pub fn rows(&self, store: &Store) -> Vec<Row> {
        store.rows::<(i64, f64, f64, f64, i64, f64)>(&format!("SELECT npc,x,y,z,state,died FROM {}_npc WHERE slot=?", self.prefix), [store.slot()])
            .into_iter().map(|r| Row { ordinal: r.0, at: [r.1, r.2, r.3], state: r.4, died: r.5 }).collect()
    }

    pub fn add(&self, store: &Store, person: &Person) {
        let [x, y, z] = person.spawn;
        store.run(&format!("INSERT OR IGNORE INTO {}_npc(slot,npc,x,y,z,state) VALUES (?,?,?,?,?,?)", self.prefix), params![store.slot(), person.ordinal, x, y, z, ALIVE]);
    }

    /// Brings the people of a step, and with the first step everybody placed on the map.
    pub fn activate(&self, store: &Store, step: i64) {
        let _ = store.all(|| {
            self.people.iter().filter(|person| person.step == step || (person.step == -1 && step == 0)).for_each(|person| self.add(store, person));
            Ok(())
        });
    }

    pub fn set(&self, store: &Store, ordinal: i64, at: [f64; 3], state: i64, died: f64) {
        let [x, y, z] = at;
        store.run(&format!("UPDATE {}_npc SET x=?,y=?,z=?,state=?,died=? WHERE slot=? AND npc=?", self.prefix), params![x, y, z, state, died, store.slot(), ordinal]);
    }
}

#[derive(Clone, Copy)]
pub struct Row {
    pub ordinal: i64,
    pub at: [f64; 3],
    pub state: i64,
    pub died: f64,
}

pub fn health(store: &Store, person: &Person) -> i64 {
    store.actor_health(person.ordinal, person.maximum).current
}

/// Everything baked for one area (`baked/area-PORT.json.gz`).
#[derive(Deserialize)]
pub struct Area {
    pub map: String,
    /// `ship`, `instance`, `city`, or `plain` for a map nobody of ours lives on.
    pub kind: String,
    pub script: Option<Script>,
    /// The pile in the ship's first doorway: the three pieces to break, and the row behind them.
    #[serde(default)]
    pub debris: Vec<u64>,
    #[serde(default)]
    pub companions: Vec<u64>,
    /// Those of the ship's first room, who come with the map and not with the script.
    #[serde(default)]
    pub standing: Vec<crate::world_push::Standing>,
    /// The city's doors, signs and passers-by: (number, where, what the game is told).
    #[serde(default)]
    pub things: Vec<(u64, [u64; 3], String)>,
    /// The game server's side of the map's story.
    pub story: Option<Story>,
    /// Who and what stands on the map as it was recorded: (the number without the instance, kind, where).
    pub who: Vec<(u64, Option<u32>, [u64; 3])>,
    /// The city's holds as the game server needs them, whole.
    #[serde(default)]
    pub held: Vec<crate::holds::Hold>,
}

#[derive(Deserialize)]
struct Port {
    port: u16,
}

#[derive(Deserialize)]
struct Ports {
    areas: Vec<Port>,
}

/// The ports of the areas of the download, in order.
pub fn ports() -> Vec<u16> {
    let mut ports: Vec<u16> = crate::data::json::<Ports>("baked/areas.json").areas.into_iter().map(|area| area.port).collect();
    ports.sort();
    ports
}

pub fn area(port: u16) -> Area {
    let mut area: Area = crate::data::json(&format!("baked/area-{port}.json.gz"));
    area.script = area.script.map(Script::ready);
    area
}
