//! A map with a story: who is placed there, who comes with which step, what can be broken, and what the game is told
//! at each step. The ship and every instance have one, as a list in the world folder that was made from a recording
//! (`ship-script.json`, `instance-MAP.json`). Here it becomes what the area's server and the game server read.
use crate::hints::Hints;
use crate::lists;
use crate::quest::Timeline;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use server::codec::Read;
use server::interest::Appear;
use server::part::Part;
use std::collections::BTreeMap;

/// Where the numbers of the ship's people and of its things start in the player file. An instance brings its own,
/// so nothing of one map is taken for something of another.
const SHIP_PEOPLE: i64 = 1000;
const SHIP_THINGS: i64 = 5000;
/// Metres from which those placed on a map come for the hero, and seconds a body lies, where a map has no own.
pub const AGGRO: f64 = 28.0;
pub const LIES: f64 = 2.5;
const MOVEMENT: i32 = 2;

/// Somebody or something of the list, as it was recorded.
#[derive(Deserialize)]
pub struct Record {
    /// Everything the game was told when it appeared.
    boot: String,
    max: Option<i64>,
    pos: Option<[f64; 3]>,
    /// Only in an instance: whether it fought the recorded player, and where it walked if it did not.
    pub hostile: Option<bool>,
    #[serde(default)]
    pub path: Vec<Leg>,
}

#[derive(Deserialize, Clone)]
pub struct Leg {
    step: Value,
    at: [f64; 3],
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Hint {
    /// Shown at once.
    Now(String),
    Later { delay: f64, wire: String },
}

#[derive(Deserialize)]
pub struct Door {
    delay: f64,
    pub wire: String,
}

#[derive(Deserialize)]
pub struct Step {
    /// The change to the objectives, as it was recorded.
    pub objective: String,
    spawn: Vec<Record>,
    guidance: Vec<Hint>,
    #[serde(default)]
    pub doors: Vec<Door>,
    pub xp: Option<f64>,
    pub player: Option<[f64; 3]>,
    /// When the step begins.
    pub trigger: Option<Map<String, Value>>,
}

/// A recorded change to something placed on the map, due when the story reaches a step.
#[derive(Deserialize)]
struct Update {
    step: Value,
    /// The last half of the recorded number of what changes.
    key: u64,
    iface: Value,
    payload: String,
}

/// A recorded change to a door, a lift or a person of an instance. `near`: where the recorded player stood.
#[derive(Deserialize)]
struct Moved {
    step: Value,
    key: Value,
    iface: Value,
    near: Option<[f64; 3]>,
    payload: Option<String>,
}

#[derive(Deserialize)]
pub struct File {
    pub prefix: Option<String>,
    npc_base: Option<i64>,
    prop_base: Option<i64>,
    pub steps: Vec<Step>,
    pub ambient: Vec<Record>,
    #[serde(default)]
    props: Vec<Record>,
    #[serde(default)]
    step_updates: Vec<Update>,
    #[serde(default)]
    object_updates: Vec<Moved>,
    // ---- only in an instance
    pub map: Option<String>,
    #[serde(default)]
    pub hostile_health: Vec<i64>,
    #[serde(default)]
    pub trigger_overrides: Map<String, Value>,
    pub exit: Option<Map<String, Value>>,
}

impl File {
    /// Everybody of the list in the order of their numbers: those placed on the map, then each step's.
    pub fn records(&self) -> impl Iterator<Item = (&Record, i64)> {
        let placed = self.ambient.iter().map(|record| (record, -1));
        placed.chain(self.steps.iter().enumerate().flat_map(|(step, line)| line.spawn.iter().map(move |record| (record, step as i64))))
    }

    pub fn first_person(&self) -> i64 {
        self.npc_base.unwrap_or(SHIP_PEOPLE)
    }
}

/// What only the open city knows about somebody.
pub struct Townsman {
    pub kind: u32,
    pub side: Option<u32>,
    /// Those who come back together.
    pub squad: u64,
    /// Seconds until its squad is back.
    pub returns: f64,
    pub fighter: bool,
    pub target: bool,
}

pub struct Person {
    /// Its number in the player file.
    pub ordinal: i64,
    pub key: u64,
    pub maximum: i64,
    pub spawn: [f64; 3],
    /// Everything the game is told when it appears.
    pub boot: Vec<u8>,
    /// Whether the server can put its own clock and place into the body when it appears.
    pub moves: bool,
    /// The step of the story that brings it; -1: there from the start.
    pub step: i64,
    /// Something that can be broken: a crate, a coupling, a terminal.
    pub prop: bool,
    pub friendly: bool,
    pub path: Vec<Leg>,
    pub town: Option<Townsman>,
}

impl Person {
    fn json(&self) -> Value {
        let path: Vec<Value> = self.path.iter().map(|leg| json!({"step": leg.step, "at": lists::place(leg.at)})).collect();
        let mut row = json!({
            "ordinal": self.ordinal, "key": self.key, "max": self.maximum, "at": lists::place(self.spawn), "boot": lists::hexed(&self.boot), "moves": self.moves,
            "step": self.step, "prop": self.prop, "friendly": self.friendly, "path": path,
        });
        if let (Some(town), Some(row)) = (&self.town, row.as_object_mut()) {
            row.extend([
                ("kind".to_string(), json!(town.kind)), ("side".to_string(), json!(town.side)), ("squad".to_string(), json!(town.squad)),
                ("returns".to_string(), lists::exact(town.returns)), ("fighter".to_string(), json!(town.fighter)), ("target".to_string(), json!(town.target)),
            ]);
        }
        row
    }
}

/// The half of a map's script that the area's server reads.
pub struct Scripted<'a> {
    pub prefix: &'a str,
    pub aggro: f64,
    /// The ground goes up and down.
    pub uneven: bool,
    pub lies: f64,
    pub people: &'a [Person],
    pub props: Vec<i64>,
    pub recorded: &'a BTreeMap<u32, i64>,
    pub changes: &'a [Value],
    pub objects: &'a [Value],
    pub holds: Vec<Value>,
}

impl Scripted<'_> {
    pub fn json(&self) -> Value {
        let people: Vec<Value> = self.people.iter().map(Person::json).collect();
        let recorded: Vec<Value> = self.recorded.iter().map(|(key, ordinal)| json!([key, ordinal])).collect();
        json!({
            "prefix": self.prefix, "aggro": lists::exact(self.aggro), "uneven": self.uneven, "lies": lists::exact(self.lies), "people": people, "props": self.props,
            "recorded": recorded, "changes": self.changes, "objects": self.objects, "holds": self.holds,
        })
    }
}

pub struct Script {
    /// The list's file name, for complaints.
    pub name: String,
    pub file: File,
    pub prefix: String,
    pub people: Vec<Person>,
    /// The last half of a recorded number, and whose it is here.
    pub recorded: BTreeMap<u32, i64>,
    pub changes: Vec<Value>,
    pub objects: Vec<Value>,
    pub quests: Timeline,
}

pub fn moves(body: &Appear) -> bool {
    body.part(MOVEMENT).is_none_or(|part| Part::read(MOVEMENT, part).is_some())
}

/// A body of the list: its bytes, and what they say.
fn body(name: &str, record: &Record) -> Result<(Vec<u8>, Appear), String> {
    let boot = lists::hex(name, &record.boot)?;
    let read = boot.strip_prefix(&server::interest::APPEAR).and_then(|rest| Appear::read(&mut Read::new(rest)));
    read.map(|body| (boot, body)).ok_or_else(|| format!("{name}: somebody's body can't be read."))
}

impl Script {
    /// `standing`: the numbers of everything the recorded map itself holds. A number says in its first half which
    /// copy of the map it belongs to, and the game ignores what belongs to another. The list's people come from
    /// another session, so they get the copy of the map here, and never a number that is taken.
    pub fn new(name: &str, file: File, standing: &[u64], quests: Timeline) -> Result<Self, String> {
        let mut copies: BTreeMap<u64, usize> = BTreeMap::new();
        standing.iter().for_each(|key| *copies.entry(key >> 32).or_default() += 1);
        let copy = copies.iter().max_by_key(|&(copy, count)| (*count, std::cmp::Reverse(*copy))).map(|(copy, _)| *copy);
        let here = |recorded: u64| {
            let Some(copy) = copy else {
                return recorded;
            };
            let mut key = copy << 32 | recorded & 0xffff_ffff;
            while standing.contains(&key) {
                key += 0x1000_0000;
            }
            key
        };
        let (first_person, first_thing) = (file.first_person(), file.prop_base.unwrap_or(SHIP_THINGS));
        let (mut people, mut recorded) = (Vec::new(), BTreeMap::new());
        for (ordinal, (record, step)) in file.records().enumerate() {
            let (ordinal, (boot, body)) = (first_person + ordinal as i64, body(name, record)?);
            recorded.insert(body.key as u32, ordinal);
            // Somebody the recording never placed or never showed the health of can't be played.
            if let (Some(spawn), Some(maximum)) = (record.pos, record.max) {
                people.push(Person { ordinal, key: here(body.key), maximum, spawn, moves: moves(&body), boot, step, prop: false, friendly: false, path: Vec::new(), town: None });
            }
        }
        for (index, record) in file.props.iter().enumerate() {
            let (ordinal, (boot, body)) = (first_thing + index as i64, body(name, record)?);
            recorded.insert(body.key as u32, ordinal);
            let (Some(spawn), Some(maximum)) = (record.pos, record.max) else {
                return Err(format!("{name}: a thing that can be broken has no place or no health."));
            };
            people.push(Person { ordinal, key: here(body.key), maximum, spawn, moves: moves(&body), boot, step: -1, prop: true, friendly: false, path: Vec::new(), town: None });
        }
        let mut changes = Vec::new();
        for update in &file.step_updates {
            if let Some(ordinal) = u32::try_from(update.key).ok().and_then(|key| recorded.get(&key)) {
                changes.push(json!({"step": update.step, "ordinal": ordinal, "part": update.iface, "data": lists::hexed(&lists::hex(name, &update.payload)?)}));
            }
        }
        let objects = file.object_updates.iter().map(|moved| json!({
            "step": moved.step, "key": moved.key, "part": moved.iface, "near": moved.near.map(lists::place), "data": moved.payload.clone().unwrap_or_default(),
        })).collect();
        Ok(Self { name: name.to_string(), prefix: file.prefix.clone().unwrap_or_else(|| "ship".to_string()), file, people, recorded, changes, objects, quests })
    }

    pub fn props(&self) -> Vec<i64> {
        self.people.iter().filter(|person| person.prop).map(|person| person.ordinal).collect()
    }

    pub fn standing(&self) -> Vec<(u64, [f64; 3])> {
        self.people.iter().map(|person| (person.key, person.spawn)).collect()
    }

    /// What the game server does step by step: the objective as the game is told it (on the way, and whole for a
    /// game that just came), the hints and the doors, each with the seconds it waits.
    pub fn steps(&self, hints: &Hints) -> Result<Vec<Map<String, Value>>, String> {
        let mut rows = Vec::new();
        for (index, step) in self.file.steps.iter().enumerate() {
            let mut lines = Vec::new();
            for hint in &step.guidance {
                let (delay, wire) = match hint {
                    Hint::Now(wire) => (0.0, wire),
                    Hint::Later { delay, wire } => (*delay, wire),
                };
                let wire = lists::hex(&self.name, wire)?;
                let mut line = json!({"delay": lists::exact(delay), "wire": lists::hexed(&wire)});
                if let Some(others) = hints.others(&wire) {
                    line["others"] = others;
                }
                lines.push(line);
            }
            let mut doors = Vec::new();
            for door in &step.doors {
                doors.push(json!({"delay": lists::exact(door.delay), "wire": lists::hexed(&lists::hex(&self.name, &door.wire)?)}));
            }
            let row = json!({"objective": lists::hexed(&self.quests.change(index)), "snapshot": lists::hexed(&self.quests.whole(index)), "guidance": lines, "doors": doors});
            rows.extend(row.as_object().cloned());
        }
        Ok(rows)
    }
}
