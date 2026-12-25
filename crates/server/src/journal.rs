//! The mission journal: what the hero has to do, how far that is, and what it pays. Missions are data
//! (`missions.json`); there is no code for a single one of them. A step counts by its kind: go there, defeat or use so
//! many of a kind, talk to somebody, finish an instance, wait some seconds, turn the movement mode on, press Warp. The
//! game draws everything from part 31 of the hero and asks for the texts itself. Every reward is paid in the same
//! write to the player file that marks it as paid.
use crate::bag::{self, Bag, Told};
use crate::character::Label;
use crate::codec::Write;
use crate::item::Item;
use crate::store::{Maybe, Store};
use crate::wire::{Wire, S};
use crate::{avatar, clock, data, lookup, news};
use rusqlite::params;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

// The kinds of steps.
const GO: i32 = 1;
pub const COUNT: i32 = 3;
const WAIT: i32 = 10;
const TALK: i32 = 11;
const INSTANCE: i32 = 14;
const MOVE: i32 = 20;
const WARP: i32 = 32;
// A mission in the player file. CALLING: everything done, the call that ends it is waiting.
const OPEN: i64 = 1;
const CALLING: i64 = 2;
pub const DONE: i64 = 3;
/// The journal's part of a hero, and its fields.
pub const PART: i32 = 31;
const FOLLOWED: u8 = 1;
const HINT: u8 = 2;
const DONE_LIST: u8 = 5;
const ACTIVE: u8 = 6;
/// How a value in a list says what it is: a number, a mission.
const NUMBER: u16 = 7;
const MISSION: u16 = 31;
// Changes to a list.
const ALL: u8 = 1;
const ADD: u8 = 2;
const SET: u8 = 3;
const REMOVE: u8 = 4;
const CLEAR: u8 = 5;
pub const NONE: u32 = u32::MAX;
/// The followed mission's area on the map: a part of the hero and its field.
const MARKS: i32 = 46;
const AREAS: u8 = 0x25;
/// Seconds until you have what an enemy dropped.
const DROP: f64 = 1.3;
const PLACES: [(&str, &str); 3] =
    [("METROPOLIS/MMET101/MMET101", "Metropolis"), ("PLAYROOMS/MPYR0107/MPYR0107", "Little Bohemia MPD Station"), ("PLAYROOMS/MPYR0208/MPYR0208", "Gorilla Grodd's Lab")];
const TABLES: [(&str, &str); 3] = [
    ("mission", "(slot INTEGER NOT NULL, mission INTEGER NOT NULL, state INTEGER NOT NULL, progress TEXT NOT NULL, paid INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (slot, mission))"),
    ("mission_followed", "(slot INTEGER PRIMARY KEY, mission INTEGER NOT NULL)"),
    ("purse", "(slot INTEGER PRIMARY KEY, cash INTEGER NOT NULL)"),
];

wire! {
    pub struct Task {
        kind: S,
        progress: u32,
        goal: u32,
        id: u32,
        /// The kind of what counts.
        area: u32,
        /// The game lists the steps up to this one together.
        closes: u8,
    }
    pub struct Reward { item: Item, u8_4c4: u8, words_4c8: [u32; 3] }
    pub struct Mission { id: u32, tasks: Vec<Task>, cash: u32, u32_38: u32, rewards: Vec<Reward>, xp: u32, u8_60: u8, u8_61: u8 }
}

impl Default for Mission {
    fn default() -> Self {
        Self { id: NONE, tasks: Vec::new(), cash: 0, u32_38: 0, rewards: Vec::new(), xp: 0, u8_60: 0, u8_61: 0 }
    }
}

#[derive(Deserialize)]
struct Begin {
    done: Vec<u32>,
    mission: u32,
    followed: u32,
}

#[derive(Deserialize)]
struct Begins {
    ship: Begin,
    skipped: Begin,
}

#[derive(Deserialize)]
pub struct InstancePlace {
    pub map: String,
    /// It only counts once the hero has left.
    #[serde(default)]
    leave: bool,
}

#[derive(Deserialize)]
pub struct Place {
    pub map: String,
    pub at: Option<[f64; 3]>,
    #[serde(default)]
    radius: f64,
}

/// One step of a mission as the data has it.
#[derive(Deserialize)]
pub struct Step {
    pub id: u32,
    pub name: String,
    pub kind: i32,
    /// The kind of what counts or who has to be talked to.
    #[serde(default)]
    pub counts: Option<u32>,
    #[serde(default)]
    how: String,
    /// These drop what the step counts.
    #[serde(default)]
    dropped_by: Vec<u32>,
    /// Done over the communicator.
    #[serde(default)]
    pub radio: bool,
    #[serde(default)]
    seconds: u32,
    /// Where it can be done, by map.
    #[serde(default)]
    spots: serde_json::Map<String, serde_json::Value>,
    #[serde(default)]
    pub instance: Option<InstancePlace>,
    #[serde(default)]
    pub place: Option<Place>,
}

#[derive(Deserialize)]
struct Area {
    id: u64,
    from_step: usize,
    #[serde(with = "data::hexed")]
    value: Vec<u8>,
}

#[derive(Deserialize)]
pub struct Giver {
    pub map: String,
    pub kind: u32,
    #[serde(with = "data::hexed")]
    pub offer: Vec<u8>,
}

#[derive(Deserialize)]
pub struct Row {
    pub id: u32,
    pub title: String,
    story: bool,
    next: Option<u32>,
    pub tasks: Vec<Step>,
    turn_in: Option<bool>,
    xp: i64,
    xp_parts: Option<i64>,
    cash: i64,
    areas: Vec<Area>,
    #[serde(with = "data::hexed")]
    text: Vec<u8>,
    #[serde(with = "data::hexed")]
    journal: Vec<u8>,
    pub giver: Option<Giver>,
}

/// A headline of the news: a mission nobody sees, that is over as it comes.
#[derive(Deserialize)]
struct Headline {
    id: u32,
    after: u32,
    seconds: f64,
    xp: i64,
    #[serde(with = "data::hexed")]
    journal: Vec<u8>,
    #[serde(with = "data::hexed")]
    message: Vec<u8>,
}

#[derive(Deserialize)]
struct File {
    begins: Begins,
    missions: Vec<Row>,
    headlines: Vec<Headline>,
}

world! {
    static DATA: File = "missions.json";
}

/// One mission as the data has it.
pub struct Kind {
    pub row: &'static Row,
    record: Mission,
    /// The steps in the order the journal shows them.
    pub tasks: Vec<&'static Step>,
    /// The experience comes in this many equal parts.
    parts: i64,
    /// Ends with a call the player has to take.
    phoned: bool,
    /// The instance itself pays the experience.
    in_instance: bool,
}

impl Kind {
    fn new(row: &'static Row) -> Option<Self> {
        let record = Mission::read(&row.journal)?;
        let tasks = record.tasks.iter().map(|task| row.tasks.iter().find(|step| step.id == task.id)).collect::<Option<Vec<_>>>()?;
        let counting = record.tasks.iter().filter(|task| task.kind.0 == COUNT).count() as i64;
        let parts = row.xp_parts.filter(|parts| *parts != 0).unwrap_or(if counting != 0 { counting } else { 1 });
        Some(Self { row, parts, phoned: row.turn_in == Some(true), in_instance: record.tasks.iter().any(|task| task.kind.0 == INSTANCE), record, tasks })
    }

    /// The items it gives.
    pub fn rewards(&self) -> impl Iterator<Item = &Item> {
        self.record.rewards.iter().map(|reward| &reward.item)
    }

    fn at(&self, progress: &[u32]) -> Mission {
        let mut mission = self.record.clone();
        mission.tasks.iter_mut().zip(progress).for_each(|(task, progress)| task.progress = *progress);
        mission
    }
}

/// What the scenes tell the journal: whether an instance is finished, and how to make it new again.
pub trait Scenes {
    /// Nothing when this map is no scene of ours.
    fn finished(&self, map: &str) -> Option<bool>;
    fn reset(&self, map: &str);
}

/// What happened to a mission, for whoever talks about it.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Started(u32),
    /// A step is this far: (mission, the step, it is full, the mission is not the followed one).
    Stepped(u32, &'static Step, bool, bool),
    /// Everything is done, the call that ends it is waiting.
    Calling(u32),
    Ended(u32),
}

impl std::fmt::Debug for Step {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "step {}", self.id)
    }
}
impl PartialEq for Step {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

enum Later {
    OneMore(u32, usize),
    Headline(&'static Headline),
}

enum Message {
    /// A change to a part of the hero.
    Part(Told),
    Whole(Vec<u8>),
}

#[derive(Default)]
struct Changed {
    followed: Option<u32>,
    hint: Option<Vec<u8>>,
    done: Vec<Vec<u8>>,
    active: Vec<Vec<u8>>,
}

pub struct Journal {
    store: Rc<Store>,
    scenes: Box<dyn Scenes>,
    pub kinds: HashMap<u32, Kind>,
    pub bag: Bag,
    /// Whose journal is open.
    pub slot: Option<i64>,
    /// (mission, how far each step is), in the order they began.
    pub active: Vec<(u32, Vec<u32>)>,
    pub done: Vec<u32>,
    /// Missions whose last call is waiting.
    pub called: HashSet<u32>,
    pub followed: u32,
    change: Changed,
    messages: Vec<Message>,
    /// When each clock step began to count.
    waiting: HashMap<(u32, usize), f64>,
    hint: String,
    area: Option<&'static Area>,
    later: Vec<(f64, Later)>,
    /// What happened since somebody last took them.
    pub events: Vec<Event>,
}

fn mission_value(mission: &Mission) -> Vec<u8> {
    [&MISSION.to_be_bytes()[..], &mission.bytes()].concat()
}

fn set(id: u32, mission: &Mission) -> Vec<u8> {
    [&[SET][..], &u64::from(id).to_be_bytes(), &mission_value(mission)].concat()
}

fn list(changes: &[Vec<u8>]) -> Vec<u8> {
    let mut out = (changes.len() as u16).to_be_bytes().to_vec();
    out.extend_from_slice(&[0, 0]);
    for change in changes {
        out.extend_from_slice(&(change.len() as u32).to_be_bytes());
        out.extend_from_slice(change);
    }
    out
}

fn hint_text(text: &str) -> Vec<u8> {
    Label { u8_01: 0, ..Label::new(text.as_bytes()) }.bytes()
}

impl Journal {
    pub fn new(store: Rc<Store>, scenes: Box<dyn Scenes>) -> Self {
        store.tables(&TABLES);
        let kinds = DATA.missions.iter().map(|row| (row.id, Kind::new(row).unwrap_or_else(|| panic!("missions.json: mission {} can't be read", row.id)))).collect();
        Self {
            bag: Bag::new(store.clone()), store, scenes, kinds, slot: None, active: Vec::new(), done: Vec::new(), called: HashSet::new(), followed: NONE,
            change: Changed::default(), messages: Vec::new(), waiting: HashMap::new(), hint: String::new(), area: None, later: Vec::new(), events: Vec::new(),
        }
    }

    fn progress(&self, mission: u32) -> Option<&Vec<u32>> {
        self.active.iter().find(|a| a.0 == mission).map(|a| &a.1)
    }

    // ---- what is saved

    /// The selected hero's journal, as it is saved. A hero without one gets a new hero's.
    pub fn open(&mut self, here: &str) {
        let slot = self.store.slot();
        if self.slot != Some(slot) {
            self.slot = Some(slot);
            self.later.clear();
        }
        let store = self.store.clone();
        if store.one::<(i64,)>("SELECT 1 FROM mission WHERE slot=?", [slot]).is_none() {
            let begin = if here.ends_with("MPYR0334") { &DATA.begins.ship } else { &DATA.begins.skipped };
            let _: Maybe<()> = store.all(|| {
                for mission in &begin.done {
                    store.run("INSERT INTO mission(slot,mission,state,progress) VALUES (?,?,?,?)", params![slot, mission, DONE, ""]);
                }
                store.run("INSERT INTO mission(slot,mission,state,progress) VALUES (?,?,?,?)", params![slot, begin.mission, OPEN, self.fresh(begin.mission)]);
                store.run("INSERT OR REPLACE INTO mission_followed VALUES (?,?)", params![slot, begin.followed]);
                Ok(())
            });
        }
        let rows: Vec<(u32, i64, String)> = store.rows("SELECT mission,state,progress FROM mission WHERE slot=? ORDER BY rowid", [slot]);
        self.done = rows.iter().filter(|row| row.1 == DONE).map(|row| row.0).collect();
        self.active = rows.iter().filter(|row| row.1 != DONE && self.kinds.contains_key(&row.0)).map(|row| (row.0, row.2.split(',').map(|p| p.parse().unwrap_or(0)).collect())).collect();
        self.called = rows.iter().filter(|row| row.1 == CALLING).map(|row| row.0).collect();
        let followed = store.one::<(u32,)>("SELECT mission FROM mission_followed WHERE slot=?", [slot]).map(|row| row.0);
        self.followed = followed.filter(|mission| self.progress(*mission).is_some()).unwrap_or(NONE);
        (self.change, self.hint, self.area) = (Changed::default(), String::new(), None);
        self.messages.clear();
        self.waiting.clear();
    }

    fn fresh(&self, mission: u32) -> String {
        vec!["0"; self.kinds.get(&mission).map_or(0, |kind| kind.tasks.len())].join(",")
    }

    pub fn cash(&self) -> u64 {
        self.store.one::<(i64,)>("SELECT cash FROM purse WHERE slot=?", [self.store.slot()]).map_or(0, |row| row.0 as u64)
    }

    // ---- what the game is told

    /// The journal's part as the hero enters a map.
    pub fn sheet(&self) -> Vec<u8> {
        let mut done = vec![ALL];
        done.extend_from_slice(&(self.done.len() as u16).to_be_bytes());
        self.done.iter().for_each(|id| (NUMBER, *id).put(&mut done));
        let mut active = vec![ALL];
        active.extend_from_slice(&(self.active.len() as u16).to_be_bytes());
        for (id, progress) in &self.active {
            active.extend_from_slice(&u64::from(*id).to_be_bytes());
            active.extend_from_slice(&mission_value(&self.kinds[id].at(progress)));
        }
        let mut out = vec![7, 0, 0x61, FOLLOWED];
        out.extend_from_slice(&self.followed.to_be_bytes());
        out.push(HINT);
        out.extend_from_slice(&hint_text(""));
        out.push(3);
        out.extend_from_slice(&Mission::default().bytes());
        out.push(4);
        out.extend_from_slice(&list(&[vec![CLEAR]]));
        out.push(DONE_LIST);
        out.extend_from_slice(&list(&[done]));
        out.push(ACTIVE);
        out.extend_from_slice(&list(&[active]));
        out
    }

    /// Everything that changed since the last time, as messages for the hero's own stream.
    pub fn flush(&mut self) -> Vec<Vec<u8>> {
        let key = avatar::key(&self.store.character(2));
        let part = |(part, data): Told| avatar::change(key, part, data);
        let mut out: Vec<Vec<u8>> = self.messages.drain(..).map(|message| match message {
            Message::Part(told) => part(told),
            Message::Whole(message) => message,
        }).collect();
        let change = std::mem::take(&mut self.change);
        let fields = [change.followed.is_some(), change.hint.is_some(), !change.done.is_empty(), !change.active.is_empty()];
        if fields.contains(&true) {
            let mut update = vec![fields.iter().filter(|f| **f).count() as u8];
            if let Some(followed) = change.followed {
                update.push(FOLLOWED);
                update.extend_from_slice(&followed.to_be_bytes());
            }
            if let Some(hint) = change.hint {
                update.push(HINT);
                update.extend_from_slice(&hint);
            }
            for (field, changes) in [(DONE_LIST, change.done), (ACTIVE, change.active)] {
                if !changes.is_empty() {
                    update.push(field);
                    update.extend_from_slice(&list(&changes));
                }
            }
            out.push(part((PART, update)));
        }
        out
    }

    // ---- a mission's life

    pub fn start(&mut self, mission: u32, follow: bool) -> bool {
        let Some(kind) = self.kinds.get(&mission).filter(|_| self.progress(mission).is_none()) else { return false };
        self.store.run("INSERT OR REPLACE INTO mission(slot,mission,state,progress) VALUES (?,?,?,?)", params![self.slot, mission, OPEN, self.fresh(mission)]);
        let progress = vec![0; kind.tasks.len()];
        let full = kind.at(&progress);
        self.active.push((mission, progress));
        self.done.retain(|done| *done != mission);
        // The game wants it empty first, then without the reward, then all of it.
        let bare = Mission { cash: 0, rewards: Vec::new(), ..full.clone() };
        self.change.active.extend([set(mission, &Mission::default()), set(mission, &bare), set(mission, &full)]);
        for task in &kind.tasks {
            // A lab that was finished before the mission doesn't count for it.
            if let Some(instance) = &task.instance {
                self.scenes.reset(&instance.map);
            }
        }
        eprintln!("    mission: {}", kind.row.title);
        news::say(&format!("New mission: {}.", kind.row.title));
        if follow {
            self.follow(mission);
        }
        self.events.push(Event::Started(mission));
        true
    }

    pub fn follow(&mut self, mission: u32) -> bool {
        if mission != NONE && self.progress(mission).is_none() {
            return false;
        }
        self.followed = mission;
        self.store.run("INSERT OR REPLACE INTO mission_followed VALUES (?,?)", params![self.slot, mission]);
        self.change.followed = Some(mission);
        true
    }

    /// A step is this far now. Pays for a full one, and ends the mission with the last.
    pub fn step(&mut self, mission: u32, index: usize, progress: u32) -> bool {
        let Some(kind) = self.kinds.get(&mission) else { return false };
        let (Some(place), Some(task)) = (self.active.iter().position(|a| a.0 == mission), kind.record.tasks.get(index)) else { return false };
        let (goal, counting) = (task.goal, task.kind.0 == COUNT);
        let progress = if task.kind.0 == WAIT { progress } else { progress.min(goal) };
        let now = &mut self.active[place].1;
        if now[index] >= goal || progress == now[index] {
            return false;
        }
        now[index] = progress;
        let over = now.iter().zip(&kind.record.tasks).all(|(p, t)| *p >= t.goal);
        let part = progress >= goal && counting && !(over && !kind.phoned);
        let saved = now.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
        let (store, slot) = (self.store.clone(), self.slot);
        let paid: Maybe<()> = store.all(|| {
            store.run("UPDATE mission SET progress=?, state=? WHERE slot=? AND mission=?", params![saved, if over && kind.phoned { CALLING } else { OPEN }, slot, mission]);
            if part { self.pay_xp(kind, kind.row.xp / kind.parts) } else { Ok(()) }
        });
        if let Err(why) = paid {
            eprintln!("    {}: not paid: {why:?}", kind.row.title);
        }
        self.change.active.push(set(mission, &kind.at(&self.active[place].1)));
        let step = kind.tasks[index];
        eprintln!("    {}: {} {progress}/{goal}", kind.row.title, step.name);
        if step.kind != WAIT {
            news::step(&kind.row.title, &step.name, progress, goal);
        }
        self.events.push(Event::Stepped(mission, step, progress >= goal, mission != self.followed));
        if over && kind.phoned {
            self.called.insert(mission);
            self.events.push(Event::Calling(mission));
        } else if over {
            self.finish(mission);
        }
        true
    }

    fn pay_xp(&self, kind: &Kind, amount: i64) -> Maybe<()> {
        if amount == 0 || kind.in_instance {
            return Ok(());
        }
        self.store.run("UPDATE mission SET paid=paid+? WHERE slot=? AND mission=?", params![amount, self.slot, kind.row.id]);
        self.store.credit_xp(self.slot.unwrap_or(1), amount)
    }

    /// Over: the rest of the experience, the cash, and the next one of the story.
    pub fn finish(&mut self, mission: u32) -> bool {
        let Some(kind) = self.kinds.get(&mission).filter(|_| self.progress(mission).is_some()) else { return false };
        let (store, slot) = (self.store.clone(), self.slot);
        let given: Maybe<Vec<(&Item, Option<Told>)>> = store.all(|| {
            let paid = store.one::<(i64,)>("SELECT paid FROM mission WHERE slot=? AND mission=? AND state!=?", params![slot, mission, DONE]).map_or(0, |row| row.0);
            self.pay_xp(kind, kind.row.xp - paid)?;
            store.run("INSERT INTO purse VALUES (?,?) ON CONFLICT(slot) DO UPDATE SET cash=cash+excluded.cash", params![slot, kind.row.cash]);
            let given = kind.record.rewards.iter().map(|reward| (&reward.item, self.bag.give(&reward.item, None))).collect();
            store.run("UPDATE mission SET state=?, progress=\"\" WHERE slot=? AND mission=?", params![DONE, slot, mission]);
            Ok(given)
        });
        let given = match given {
            Ok(given) => given,
            Err(why) => {
                eprintln!("    {}: not finished: {why:?}", kind.row.title);
                return false;
            }
        };
        self.active.retain(|a| a.0 != mission);
        self.called.remove(&mission);
        self.done.push(mission);
        self.change.done.push([&[ADD][..], &NUMBER.to_be_bytes(), &mission.to_be_bytes()].concat());
        self.change.active.push([&[REMOVE][..], &u64::from(mission).to_be_bytes()].concat());
        if kind.row.cash != 0 {
            self.messages.push(Message::Part((bag::PART, Bag::cash_change(self.cash()))));
        }
        eprintln!("    mission done: {}, {} xp, {} cash", kind.row.title, kind.row.xp, kind.row.cash);
        news::say(&format!("Finished {}.", kind.row.title));
        if kind.row.cash != 0 {
            news::say(&format!("Got ${}.", kind.row.cash));
        }
        for (item, told) in &given {
            news::say(&if told.is_some() { format!("Got {}.", bag::what(item)) } else { "Your bag is full.".to_string() });
        }
        let got: Vec<Item> = given.iter().filter(|(_, told)| told.is_some()).map(|(item, _)| (*item).clone()).collect();
        if !got.is_empty() {
            self.messages.extend(given.into_iter().filter_map(|(_, told)| told).map(Message::Part));
            self.messages.push(Message::Whole(bag::got(&got)));
        }
        let followed = self.followed == mission || self.followed == NONE && kind.row.story;
        match kind.row.next {
            Some(next) => drop(self.start(next, followed)),
            None if followed => drop(self.follow(NONE)),
            None => {}
        }
        for headline in DATA.headlines.iter().filter(|headline| headline.after == mission) {
            self.soon(headline.seconds, Later::Headline(headline));
        }
        self.events.push(Event::Ended(mission));
        true
    }

    fn soon(&mut self, seconds: f64, what: Later) {
        self.later.push((clock::now() + seconds, what));
    }

    fn headline(&mut self, row: &'static Headline) {
        if self.done.contains(&row.id) {
            return;
        }
        let (store, slot) = (self.store.clone(), self.slot);
        let paid: Maybe<()> = store.all(|| {
            store.run("INSERT INTO mission VALUES (?,?,?,\"\",?)", params![slot, row.id, DONE, row.xp]);
            store.credit_xp(slot.unwrap_or(1), row.xp)
        });
        if let Err(why) = paid {
            eprintln!("    headline {}: not paid: {why:?}", row.id);
            return;
        }
        self.done.push(row.id);
        self.change.done.push([&[ADD][..], &NUMBER.to_be_bytes(), &row.id.to_be_bytes()].concat());
        self.change.active.push([&[SET][..], &u64::from(row.id).to_be_bytes(), &MISSION.to_be_bytes(), &row.journal].concat());
        self.change.active.push([&[REMOVE][..], &u64::from(row.id).to_be_bytes()].concat());
        self.messages.push(Message::Whole(row.message.clone()));
    }

    // ---- what happens in the world

    /// The open steps of one kind: (mission, which step, the step as the data has it, how far it is).
    fn steps(&self, wanted: i32) -> Vec<(u32, usize, &'static Step, u32)> {
        let mut out = Vec::new();
        for (mission, progress) in &self.active {
            for (n, task) in self.stage(*mission) {
                if task.kind.0 == wanted && progress[n] < task.goal {
                    out.push((*mission, n, self.kinds[mission].tasks[n], progress[n]));
                }
            }
        }
        out
    }

    /// The steps that count now: up to the one that closes the stage, which the game lists together.
    fn stage(&self, mission: u32) -> Vec<(usize, &Task)> {
        let (Some(kind), Some(progress)) = (self.kinds.get(&mission), self.progress(mission)) else { return Vec::new() };
        let mut out = Vec::new();
        for (n, task) in kind.record.tasks.iter().enumerate() {
            out.push((n, task));
            if task.closes != 0 {
                if out.iter().any(|(i, t)| progress[*i] < t.goal) {
                    break;
                }
                out.clear();
            }
        }
        out
    }

    /// One of this kind was defeated ("defeat"), used ("use") or is out of danger ("protect").
    pub fn count(&mut self, kind: u32, how: &str) {
        for (mission, n, task, progress) in self.steps(COUNT) {
            if task.how == how && task.dropped_by.contains(&kind) {
                self.soon(DROP, Later::OneMore(mission, n));
            } else if task.how == how && task.counts == Some(kind) {
                self.step(mission, n, progress + 1);
            }
        }
    }

    pub fn talked(&mut self, kind: u32) -> Vec<bool> {
        self.steps(TALK).into_iter().filter(|step| step.2.counts == Some(kind)).map(|(mission, n, _, _)| self.step(mission, n, 1)).collect()
    }

    /// The talk over the communicator is over.
    pub fn called_back(&mut self) {
        for (mission, n, task, _) in self.steps(TALK) {
            if task.radio {
                self.step(mission, n, 1);
            }
        }
    }

    fn open_step(&self, mission: u32) -> Option<usize> {
        let (kind, progress) = (self.kinds.get(&mission)?, self.progress(mission)?);
        kind.record.tasks.iter().enumerate().find(|(n, task)| progress[*n] < task.goal).map(|(n, _)| n)
    }

    /// The step the followed mission is at.
    pub fn current(&self) -> Option<&'static Step> {
        Some(self.kinds.get(&self.followed)?.tasks[self.open_step(self.followed)?])
    }

    /// (map, spot) where a mission goes on, as far as the recordings know.
    pub fn next_place(&self, mission: u32) -> Option<(String, [f64; 3])> {
        let task = self.kinds.get(&mission)?.tasks[self.open_step(mission)?];
        if let Some((place, at)) = task.place.as_ref().and_then(|place| Some((place, place.at?))) {
            return Some((place.map.clone(), at));
        }
        let (map, spots) = task.spots.iter().next()?;
        Some((map.clone(), serde_json::from_value(spots.get(0)?.clone()).ok()?))
    }

    /// Whether a mission is about this instance. Then its reward is the mission's, and comes on the way out.
    pub fn pays_for(&self, map: &str) -> bool {
        self.kinds.values().any(|kind| kind.tasks.iter().any(|task| task.instance.as_ref().is_some_and(|instance| instance.map == map)))
    }

    /// The map of the instance a mission is about now.
    pub fn next_instance(&self, mission: u32) -> Option<String> {
        self.steps(INSTANCE).into_iter().find(|step| step.0 == mission).and_then(|step| Some(step.2.instance.as_ref()?.map.clone()))
    }

    /// The movement mode is on (flight, super speed, acrobatics).
    pub fn moving(&mut self) {
        for (mission, n, _, _) in self.steps(MOVE) {
            self.step(mission, n, 1);
        }
    }

    pub fn warped(&mut self, mission: u32) {
        for (other, n, _, _) in self.steps(WARP) {
            if other == mission {
                self.step(mission, n, 1);
            }
        }
    }

    /// Every tick: where the hero is, and what waits for a clock or an instance.
    pub fn look(&mut self, here: &str, at: [f64; 3]) {
        let now = clock::now();
        for (mission, n, task, _) in self.steps(INSTANCE) {
            let Some(place) = &task.instance else { continue };
            // Out of the ship by the developer menu: there is no way back in, so standing where the next step is counts too.
            let after = self.kinds[&mission].tasks.get(n + 1).and_then(|next| next.place.as_ref()).is_some_and(|next| next.map == here);
            if self.scenes.finished(&place.map) == Some(true) && (here != place.map || !place.leave) || after {
                self.step(mission, n, 1);
            }
        }
        for (mission, n, task, _) in self.steps(GO) {
            let Some(place) = &task.place else { continue };
            if here == place.map && place.at.is_none_or(|spot| (at[0] - spot[0]).hypot(at[1] - spot[1]) <= place.radius) {
                self.step(mission, n, 1);
            }
        }
        let clocks = self.steps(WAIT);
        self.waiting = clocks.iter().map(|(m, n, _, _)| ((*m, *n), self.waiting.get(&(*m, *n)).copied().unwrap_or(now))).collect();
        for (mission, n, task, _) in clocks {
            if now - self.waiting[&(mission, n)] >= f64::from(task.seconds) {
                self.step(mission, n, task.seconds);
            }
        }
        let (due, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.later).into_iter().partition(|(at, _)| *at <= now);
        self.later = later;
        for (_, what) in due {
            match what {
                Later::OneMore(mission, index) => {
                    if let Some(progress) = self.progress(mission).and_then(|progress| progress.get(index).copied()) {
                        self.step(mission, index, progress + 1);
                    }
                }
                Later::Headline(row) => self.headline(row),
            }
        }
        self.marks(here);
    }

    /// The followed mission's area on the map, and the line that says on which map it goes on.
    fn marks(&mut self, here: &str) {
        let (mut area, mut hint) = (None, String::new());
        if let (Some(kind), Some(step)) = (self.kinds.get(&self.followed), self.open_step(self.followed)) {
            area = kind.row.areas.iter().rev().find(|area| area.from_step <= step);
            let maps = Self::maps(kind.tasks[step]);
            if let Some(place) = maps.first().filter(|_| !maps.iter().any(|map| *map == here)).and_then(|first| PLACES.iter().find(|place| place.0 == *first)) {
                hint = format!("Go to {} to Continue Your Mission", place.1);
            }
        }
        if hint != self.hint {
            self.change.hint = Some(hint_text(&hint));
            self.hint = hint;
        }
        if area.map(|area| area.id) != self.area.map(|area| area.id) {
            let gone = self.area.map(|old| [&[REMOVE][..], &old.id.to_be_bytes()].concat());
            let come = area.map(|new| [&[SET][..], &new.id.to_be_bytes(), &new.value].concat());
            for change in gone.into_iter().chain(come) {
                let mut update = vec![1, AREAS, 0, 1, 0, 0];
                update.extend_from_slice(&(change.len() as u32).to_be_bytes());
                update.extend_from_slice(&change);
                self.messages.push(Message::Part((MARKS, update)));
            }
            self.area = area;
        }
    }

    /// The maps a step can be done on.
    fn maps(task: &Step) -> Vec<&str> {
        match (&task.instance, &task.place) {
            (Some(instance), _) => vec![&instance.map],
            (None, Some(place)) => place.at.iter().map(|_| place.map.as_str()).collect(),
            (None, None) if task.radio => Vec::new(),
            (None, None) => task.spots.keys().map(String::as_str).collect(),
        }
    }

    /// The texts of the missions among the things the game looks up, and the questions that are left for others.
    pub fn texts(&self, asked: &lookup::Asked) -> (Vec<Vec<u8>>, lookup::Asked) {
        let (mut out, mut rest) = (Vec::new(), Vec::new());
        for (name, numbers) in asked {
            let mine: Vec<&Kind> = numbers.iter().filter_map(|number| self.kinds.get(number)).collect();
            if !mine.is_empty() {
                // Mission texts are the third of an answer's lists.
                let mut answer = lookup::ANSWER.to_be_bytes().to_vec();
                answer.extend_from_slice(&name.to_be_bytes());
                answer.unsigned(0).unsigned(0).unsigned(mine.len() as u32);
                mine.iter().for_each(|kind| answer.extend_from_slice(&kind.row.text));
                answer.extend_from_slice(&[0x10; 30]);
                out.push(answer);
            }
            let left: Vec<u32> = numbers.iter().copied().filter(|number| !self.kinds.contains_key(number)).collect();
            if !left.is_empty() {
                rest.push((*name, left));
            }
        }
        (out, rest)
    }
}
