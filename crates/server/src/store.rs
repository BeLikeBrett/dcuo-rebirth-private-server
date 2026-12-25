//! The player file: every hero, where it stands, what it has and what it has done. It is the same SQLite file the Python
//! server wrote, so heroes made there load here. Nothing about a hero is kept anywhere else: what is not in here is gone
//! when the server stops.
use crate::character::{self, Character};
use crate::numbers;
use crate::powers::Power;
use crate::{clock, powers};
use rusqlite::types::Value;
use rusqlite::{params, Connection, Params, Row};
use std::cell::Cell;
use std::path::Path;

/// Why something a player tried did not happen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum No {
    Power,
    Cooldown,
    Down,
    Other(&'static str),
}
pub type Maybe<T> = Result<T, No>;

pub fn no<T>(why: &'static str) -> Maybe<T> {
    Err(No::Other(why))
}

/// A row as Rust values: `(i64, Vec<u8>)` and so on.
pub trait Got: for<'a> TryFrom<&'a Row<'a>, Error = rusqlite::Error> {}
impl<T: for<'a> TryFrom<&'a Row<'a>, Error = rusqlite::Error>> Got for T {}

pub const SLOTS_SHOWN: u32 = 999;
pub const FIRST_NUMBER: u32 = 101;
pub const POLICY: i64 = 2;
pub const FULL_SUPERCHARGE: i64 = 10000;
/// Before a hero's own numbers were kept.
const OLD_POWER: i64 = 698;

#[derive(Clone, Debug, PartialEq)]
pub struct Location {
    pub map: Vec<u8>,
    /// Position and facing as the game sends them: the bits of three floats each.
    pub at: [u32; 3],
    pub facing: [u32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pool {
    pub current: i64,
    pub maximum: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rewards {
    pub xp: i64,
    pub combat_complete: bool,
}

/// What the hero creator's choices were.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Choices {
    pub faction: u32,
    pub body: u32,
    pub mentor: u32,
    pub origin: u32,
    pub power: u32,
    pub weapon: u32,
    pub weapon_style: u32,
    pub movement: u32,
    pub personality: u32,
    pub height_bits: u32,
}

/// A cast one part of the server tells the others about.
#[derive(Clone, Debug, PartialEq)]
pub struct Cast {
    pub ability: u32,
    pub actor: i64,
    pub vector: [u32; 3],
    pub primary: Vec<u8>,
    pub secondary: Vec<u8>,
}

const TABLES: &[(&str, &str)] = &[
    ("tutorial_burning", "(slot INTEGER NOT NULL, actor INTEGER NOT NULL, expires REAL NOT NULL, next_tick REAL NOT NULL, PRIMARY KEY (slot, actor))"),
    ("fire_ward", "(slot INTEGER PRIMARY KEY, until REAL NOT NULL, heal INTEGER NOT NULL, hits INTEGER NOT NULL)"),
    ("ice_reflection", "(slot INTEGER PRIMARY KEY, until REAL NOT NULL)"),
    ("health_regen", "(slot INTEGER PRIMARY KEY, updated REAL NOT NULL, hurt REAL NOT NULL)"),
    ("rage_status", "(slot INTEGER NOT NULL, kind TEXT NOT NULL, actor INTEGER NOT NULL, expires REAL NOT NULL, next_tick REAL NOT NULL, amount INTEGER NOT NULL, ability INTEGER NOT NULL, PRIMARY KEY(slot,kind,actor))"),
    ("supercharge", "(slot INTEGER PRIMARY KEY, current INTEGER NOT NULL)"),
    ("hope_status", "(slot INTEGER NOT NULL, kind TEXT NOT NULL, actor INTEGER NOT NULL, expires REAL NOT NULL, amount INTEGER NOT NULL, PRIMARY KEY (slot, kind, actor))"),
    ("hope_combo", "(slot INTEGER PRIMARY KEY, root INTEGER NOT NULL, stage INTEGER NOT NULL, started REAL NOT NULL, updated REAL NOT NULL, target INTEGER NOT NULL, last_frame INTEGER NOT NULL)"),
    ("level_progression", "(slot INTEGER PRIMARY KEY, credited INTEGER NOT NULL, unspent INTEGER NOT NULL, policy_version INTEGER NOT NULL DEFAULT 2)"),
    ("location", "(slot INTEGER PRIMARY KEY, map BLOB NOT NULL, x INTEGER NOT NULL, y INTEGER NOT NULL, z INTEGER NOT NULL, fx INTEGER NOT NULL DEFAULT 1065353216, fy INTEGER NOT NULL DEFAULT 0, fz INTEGER NOT NULL DEFAULT 0)"),
    ("character", "(slot INTEGER PRIMARY KEY, selection BLOB NOT NULL)"),
    ("vitals", "(slot INTEGER PRIMARY KEY, current INTEGER NOT NULL, maximum INTEGER NOT NULL)"),
    ("power", "(slot INTEGER PRIMARY KEY, current INTEGER NOT NULL, maximum INTEGER NOT NULL)"),
    ("power_regen", "(slot INTEGER PRIMARY KEY, updated REAL NOT NULL)"),
    ("ability_cooldown", "(slot INTEGER NOT NULL, ability INTEGER NOT NULL, ready_at REAL NOT NULL, PRIMARY KEY (slot, ability))"),
    ("choices", "(slot INTEGER PRIMARY KEY, request BLOB, faction INTEGER, body INTEGER, mentor INTEGER, origin INTEGER, power INTEGER, weapon INTEGER, weapon_style INTEGER, movement INTEGER, personality INTEGER, height_bits INTEGER)"),
    ("start", "(slot INTEGER PRIMARY KEY, tutorial INTEGER NOT NULL)"),
    ("tutorial_progress", "(slot INTEGER PRIMARY KEY, debris INTEGER NOT NULL)"),
    ("tutorial_stage", "(slot INTEGER PRIMARY KEY, stage INTEGER NOT NULL)"),
    ("tutorial_actor", "(slot INTEGER NOT NULL, actor INTEGER NOT NULL, current INTEGER NOT NULL, maximum INTEGER NOT NULL, PRIMARY KEY (slot, actor))"),
    ("tutorial_reward", "(slot INTEGER PRIMARY KEY, xp INTEGER NOT NULL, combat_complete INTEGER NOT NULL)"),
    ("combat_event", "(id INTEGER PRIMARY KEY AUTOINCREMENT, slot INTEGER NOT NULL, created REAL NOT NULL, actor INTEGER NOT NULL, damage INTEGER NOT NULL, result INTEGER NOT NULL, ability INTEGER NOT NULL)"),
    ("tutorial_cast", "(id INTEGER PRIMARY KEY AUTOINCREMENT, slot INTEGER NOT NULL, created REAL NOT NULL, ability INTEGER NOT NULL, actor INTEGER NOT NULL, x INTEGER NOT NULL DEFAULT 0, y INTEGER NOT NULL DEFAULT 0, z INTEGER NOT NULL DEFAULT 0, primary_asset BLOB NOT NULL, secondary_asset BLOB NOT NULL)"),
    ("known_ability", "(slot INTEGER NOT NULL, ability INTEGER NOT NULL, PRIMARY KEY (slot, ability))"),
    ("tray", "(slot INTEGER NOT NULL, position INTEGER NOT NULL, ability INTEGER NOT NULL, PRIMARY KEY (slot, position))"),
    ("selected", "(k INTEGER PRIMARY KEY CHECK(k=1), slot INTEGER NOT NULL)"),
];

pub struct Store {
    pub db: Connection,
    /// How many `all` are open inside each other: only the outermost one saves.
    depth: Cell<u32>,
}

fn oops(error: rusqlite::Error) -> rusqlite::Error {
    eprintln!("player file: {error}");
    error
}

/// A name is 3 to 24 plain letters, digits and signs, with single spaces inside. This server's own rule.
pub fn valid_name(name: &[u8]) -> bool {
    (3..=24).contains(&name.len()) && name.iter().all(|c| (0x20..0x7f).contains(c)) && name[0] != b' ' && name[name.len() - 1] != b' ' && !name.windows(2).any(|w| w == b"  ")
}

impl Store {
    pub fn open(path: &Path) -> rusqlite::Result<Store> {
        if let Some(folder) = path.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        let db = Connection::open(path)?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "synchronous", "NORMAL")?;
        db.set_prepared_statement_cache_capacity(256);
        let store = Store { db, depth: Cell::new(0) };
        store.db.execute_batch("BEGIN IMMEDIATE")?;
        for (name, columns) in TABLES {
            store.db.execute_batch(&format!("CREATE TABLE IF NOT EXISTS {name} {columns}"))?;
        }
        store.db.execute_batch("COMMIT")?;
        Ok(store)
    }

    /// Makes the tables of one part of the server, which keeps its own SQL.
    pub fn tables(&self, tables: &[(&str, &str)]) {
        for (name, columns) in tables {
            self.run(&format!("CREATE TABLE IF NOT EXISTS {name} {columns}"), ());
        }
    }

    pub fn one<T: Got>(&self, sql: &str, with: impl Params) -> Option<T> {
        let mut statement = self.db.prepare_cached(sql).map_err(oops).ok()?;
        let mut rows = statement.query(with).map_err(oops).ok()?;
        let row = rows.next().map_err(oops).ok()??;
        T::try_from(row).map_err(oops).ok()
    }

    pub fn rows<T: Got>(&self, sql: &str, with: impl Params) -> Vec<T> {
        let mut out = Vec::new();
        let Ok(mut statement) = self.db.prepare_cached(sql).map_err(oops) else { return out };
        let Ok(mut rows) = statement.query(with).map_err(oops) else { return out };
        while let Ok(Some(row)) = rows.next().map_err(oops) {
            if let Ok(row) = T::try_from(row).map_err(oops) {
                out.push(row);
            }
        }
        out
    }

    pub fn run(&self, sql: &str, with: impl Params) -> usize {
        self.db.prepare_cached(sql).and_then(|mut statement| statement.execute(with)).map_err(oops).unwrap_or(0)
    }

    /// Everything `work` writes is saved together, or, when it says no, not at all.
    pub fn all<T>(&self, work: impl FnOnce() -> Maybe<T>) -> Maybe<T> {
        if self.depth.get() == 0 {
            self.run("BEGIN IMMEDIATE", ());
        }
        self.depth.set(self.depth.get() + 1);
        let result = work();
        self.depth.set(self.depth.get() - 1);
        if self.depth.get() == 0 {
            self.run(if result.is_ok() { "COMMIT" } else { "ROLLBACK" }, ());
        }
        result
    }

    /// A copy of the whole player file as it is now.
    pub fn copy(&self, to: &Path) -> rusqlite::Result<()> {
        let _ = std::fs::remove_file(to);
        self.db.execute("VACUUM INTO ?1", [to.to_string_lossy()]).map(drop)
    }

    /// After work broke off in the middle of `all`: nothing of it is kept.
    pub fn recover(&self) {
        if self.depth.replace(0) > 0 {
            self.run("ROLLBACK", ());
        }
    }

    // ---- heroes

    pub fn characters(&self) -> Vec<(i64, Character)> {
        self.rows::<(i64, Vec<u8>)>("SELECT slot,selection FROM character ORDER BY slot", ()).into_iter().filter_map(|(slot, blob)| Some((slot, character::from_stored(&blob)?))).collect()
    }

    pub fn record(&self, slot: i64) -> Option<Character> {
        character::from_stored(&self.one::<(Vec<u8>,)>("SELECT selection FROM character WHERE slot=?", [slot])?.0)
    }

    pub fn put_record(&self, slot: i64, record: &Character) {
        self.run("INSERT OR REPLACE INTO character VALUES (?,?)", params![slot, character::stored(record)]);
    }

    /// The hero picked on the character screen: the first one when none was.
    pub fn selected(&self) -> Option<i64> {
        self.one::<(i64,)>("SELECT s.slot FROM selected s JOIN character c ON c.slot=s.slot", ()).or_else(|| self.one::<(Option<i64>,)>("SELECT MIN(slot) FROM character", ()).and_then(|r| r.0.map(|slot| (slot,)))).map(|r| r.0)
    }

    pub fn slot(&self) -> i64 {
        self.selected().unwrap_or(1)
    }

    pub fn select(&self, slot: i64) -> Maybe<()> {
        if self.one::<(i64,)>("SELECT 1 FROM character WHERE slot=?", [slot]).is_none() {
            return no("no such hero");
        }
        self.run("INSERT OR REPLACE INTO selected VALUES (1,?)", [slot]);
        Ok(())
    }

    /// The selected hero. An empty player file gets a first one.
    pub fn character(&self, world: u32) -> Character {
        let slot = match self.selected() {
            Some(slot) => slot,
            None => {
                let slot = self.create(b"Local Hero", world).map(|made| made.0).unwrap_or(1);
                let _ = self.select(slot);
                slot
            }
        };
        self.record(slot).unwrap_or_default()
    }

    pub fn save_character(&self, record: &Character) {
        self.put_record(self.slot(), record);
    }

    fn new_slot(&self, name: &[u8]) -> Maybe<i64> {
        let existing = self.characters();
        if existing.iter().any(|(_, record)| record.name.eq_ignore_ascii_case(name)) {
            return no("the name is taken");
        }
        let slot = existing.iter().map(|(slot, _)| *slot).max().unwrap_or(0) + 1;
        self.forget(slot, &[]);
        Ok(slot)
    }

    /// A hero made in the game's creator. `record` has everything but who it is.
    pub fn create_from_request(&self, request: &[u8], mut record: Character, choices: &Choices) -> Maybe<(i64, Character)> {
        if !valid_name(&record.name) {
            return no("not a name");
        }
        self.all(|| {
            let slot = self.new_slot(&record.name)?;
            (record.world.0, record.number, record.level.0) = (2, FIRST_NUMBER + slot as u32 - 1, 1);
            self.run("INSERT INTO character VALUES (?,?)", params![slot, character::stored(&record)]);
            self.fill_pools(slot, 1);
            let c = choices;
            self.run("INSERT OR REPLACE INTO choices VALUES (?,?,?,?,?,?,?,?,?,?,?,?)", params![slot, request, c.faction, c.body, c.mentor, c.origin, c.power, c.weapon, c.weapon_style, c.movement, c.personality, c.height_bits]);
            Ok((slot, record))
        })
    }

    /// A hero nobody designed: what an empty player file starts with.
    pub fn create(&self, name: &[u8], world: u32) -> Maybe<(i64, Character)> {
        self.all(|| {
            let slot = self.new_slot(name)?;
            let record = character::plain(name, world, FIRST_NUMBER + slot as u32 - 1);
            self.run("INSERT INTO character VALUES (?,?)", params![slot, character::stored(&record)]);
            self.fill_pools(slot, 1);
            Ok((slot, record))
        })
    }

    /// Full health and power for a hero of this level.
    pub fn fill_pools(&self, slot: i64, level: u32) {
        let numbers = numbers::profile(level);
        self.run("INSERT OR REPLACE INTO vitals VALUES (?,?,?)", params![slot, numbers.health, numbers.health]);
        self.run("INSERT OR REPLACE INTO power VALUES (?,?,?)", params![slot, numbers.power, numbers.power]);
    }

    /// The first Play of a hero from the creator: remembers whether it wanted the tutorial. False: it was played before.
    pub fn mark_played(&self, slot: i64, tutorial: bool) -> bool {
        let Some(mut record) = self.record(slot) else { return false };
        if record.u8_344 != 0 && record.u8_345 != 0 {
            return false;
        }
        (record.u8_344, record.u8_345) = (1, 1);
        let _ = self.all(|| {
            self.run("UPDATE character SET selection=? WHERE slot=?", params![character::stored(&record), slot]);
            self.run("INSERT OR REPLACE INTO start VALUES (?,?)", params![slot, tutorial as i64]);
            Ok(())
        });
        true
    }

    /// Whether the selected hero asked for the tutorial when it was first played. None: it was never asked.
    pub fn wants_tutorial(&self) -> Option<bool> {
        self.one::<(i64,)>("SELECT tutorial FROM start WHERE slot=?", [self.slot()]).map(|r| r.0 != 0)
    }

    /// Every table with rows of single heroes, whatever part of the server made it.
    pub fn slot_tables(&self) -> Vec<String> {
        self.rows::<(String,)>("SELECT name FROM sqlite_master WHERE type='table'", ()).into_iter().map(|r| r.0)
            .filter(|name| self.rows::<(i64, String)>(&format!("SELECT cid,name FROM pragma_table_info('{name}')"), ()).iter().any(|c| c.1 == "slot")).collect()
    }

    /// Everything this slot has done, whatever part of the server kept it, but for the tables in `keep`.
    pub fn forget(&self, slot: i64, keep: &[&str]) {
        for table in self.slot_tables().iter().filter(|table| !keep.contains(&table.as_str())) {
            self.run(&format!("DELETE FROM \"{table}\" WHERE slot=?"), [slot]);
        }
    }

    /// The names of a table's columns.
    pub fn columns(&self, table: &str) -> Vec<String> {
        self.rows::<(i64, String)>(&format!("SELECT cid,name FROM pragma_table_info('{table}')"), ()).into_iter().map(|column| column.1).collect()
    }

    /// A hero's rows of a table as they are, in the order they were written, for copies of a whole hero.
    pub fn whole(&self, table: &str, slot: i64) -> Vec<Vec<Value>> {
        let width = self.columns(table).len();
        let mut out = Vec::new();
        let Ok(mut statement) = self.db.prepare(&format!("SELECT * FROM \"{table}\" WHERE slot=? ORDER BY rowid")).map_err(oops) else { return out };
        let Ok(mut rows) = statement.query([slot]).map_err(oops) else { return out };
        while let Ok(Some(row)) = rows.next().map_err(oops) {
            out.push((0..width).map(|at| row.get(at).unwrap_or(Value::Null)).collect());
        }
        out
    }

    pub fn put_whole(&self, table: &str, columns: &[&str], row: Vec<Value>) {
        let names: Vec<String> = columns.iter().map(|name| format!("\"{name}\"")).collect();
        self.run(&format!("INSERT INTO \"{table}\" ({}) VALUES ({})", names.join(","), vec!["?"; row.len()].join(",")), rusqlite::params_from_iter(row));
    }

    pub fn delete(&self, slot: i64) -> Maybe<()> {
        self.all(|| {
            if self.one::<(i64,)>("SELECT 1 FROM character WHERE slot=?", [slot]).is_none() {
                return no("no such hero");
            }
            self.forget(slot, &[]);
            Ok(())
        })
    }

    pub fn choices(&self) -> Option<Choices> {
        type Row = (Option<u32>, Option<u32>, Option<u32>, Option<u32>, Option<u32>, Option<u32>, Option<u32>, Option<u32>, Option<u32>, Option<u32>);
        let r: Row = self.one("SELECT faction,body,mentor,origin,power,weapon,weapon_style,movement,personality,height_bits FROM choices WHERE slot=?", [self.slot()])?;
        let v = |x: Option<u32>| x.unwrap_or(0);
        Some(Choices { faction: v(r.0), body: v(r.1), mentor: v(r.2), origin: v(r.3), power: v(r.4), weapon: v(r.5), weapon_style: v(r.6), movement: v(r.7), personality: v(r.8), height_bits: v(r.9) })
    }

    // ---- levels

    /// Makes level, pools, skill points and abilities fit the experience the hero has. Inside the caller's `all`.
    fn sync_level(&self, slot: i64) -> Maybe<()> {
        let xp = self.one::<(i64,)>("SELECT xp FROM tutorial_reward WHERE slot=?", [slot]).ok_or(No::Other("no experience kept"))?.0;
        let mut record = self.record(slot).ok_or(No::Other("no such hero"))?;
        let level = numbers::level_for(xp);
        let gained = level > record.level.0;
        if gained {
            record.level.0 = level;
            self.run("UPDATE character SET selection=? WHERE slot=?", params![character::stored(&record), slot]);
        }
        let power = Power::named(record.power_name());
        let (mut credited, mut unspent, version) = self.one::<(i64, i64, i64)>("SELECT credited,unspent,policy_version FROM level_progression WHERE slot=?", [slot]).unwrap_or((0, 0, POLICY));
        if version == 1 {
            // The first rule gave a point every level; what was given too much is taken back, if it wasn't spent.
            let excess = (credited - numbers::profile(level).skill_points).max(0);
            if unspent < excess {
                return no("points of the old rule were spent");
            }
            credited -= excess;
            unspent -= excess;
        } else if version != POLICY {
            return no("a skill point rule this server doesn't know");
        }
        let tray = self.rows::<(i64, u32)>("SELECT position,ability FROM tray WHERE slot=?", [slot]);
        let mut known: Vec<u32> = self.rows::<(u32,)>("SELECT ability FROM known_ability WHERE slot=?", [slot]).into_iter().map(|r| r.0).collect();
        if power == Power::Fire {
            known.extend(tray.iter().map(|t| t.1));
        }
        if level < record.level.0 {
            return no("less experience than its level needs");
        }
        let profile = numbers::profile(level);
        if !(0..numbers::MAX_LEVEL as i64).contains(&credited) || credited > profile.skill_points || unspent < 0 {
            return no("more skill points than the level gives");
        }
        let grant = profile.skill_points - credited;
        let mut new: Vec<u32> = power.unlocked(level).unwrap_or_default().into_iter().filter(|ability| !known.contains(ability)).collect();
        new.sort_unstable();
        new.dedup();
        for (table, maximum) in [("vitals", profile.health), ("power", profile.power)] {
            if let Some((current, old)) = self.one::<(i64, i64)>(&format!("SELECT current,maximum FROM {table} WHERE slot=?"), [slot]) {
                let current = if gained { maximum } else { numbers::resize(current, old, maximum) };
                self.run(&format!("UPDATE {table} SET current=?,maximum=? WHERE slot=?"), params![current, maximum, slot]);
            }
        }
        self.run("INSERT OR REPLACE INTO level_progression VALUES (?,?,?,?)", params![slot, profile.skill_points, unspent + grant, POLICY]);
        for ability in &new {
            self.run("INSERT OR IGNORE INTO known_ability VALUES (?,?)", params![slot, ability]);
        }
        match power {
            Power::Hope => {
                for (position, ability) in power.unlocked(level).unwrap_or_default().into_iter().enumerate() {
                    self.run("INSERT OR IGNORE INTO tray VALUES (?,?,?)", params![slot, position as i64, ability]);
                }
            }
            Power::Rage => {
                let eligible = power.unlocked(level).unwrap_or_default();
                for (position, ability) in powers::SETS.rage.bar.iter().enumerate() {
                    if eligible.contains(ability) {
                        self.run("INSERT OR IGNORE INTO tray VALUES (?,?,?)", params![slot, position as i64, ability]);
                    }
                }
            }
            Power::Fire => {
                // New abilities go into the free places of the bar, the earliest unlock first.
                new.sort_by_key(|ability| powers::fire_row(*ability).map_or(0, |row| row.level));
                let free = (0..6).filter(|position| !tray.iter().any(|t| t.0 == *position));
                for (position, ability) in free.zip(&new) {
                    self.run("INSERT OR IGNORE INTO tray VALUES (?,?,?)", params![slot, position, ability]);
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// For heroes from before the level numbers were known. Their bar is left alone.
    pub fn sync_progression(&self) -> Maybe<()> {
        let slot = self.slot();
        self.all(|| {
            self.run("INSERT OR IGNORE INTO tutorial_reward VALUES (?,0,0)", [slot]);
            self.sync_level(slot)
        })
    }

    /// Makes the selected hero this level (1-30): experience, pools, skill points and its power's abilities.
    pub fn set_level(&self, level: u32) -> Maybe<()> {
        if !(1..=numbers::MAX_LEVEL).contains(&level) {
            return no("not a level");
        }
        let slot = self.slot();
        self.all(|| {
            let mut record = self.record(slot).ok_or(No::Other("no such hero"))?;
            record.level.0 = level;
            self.run("UPDATE character SET selection=? WHERE slot=?", params![character::stored(&record), slot]);
            self.run("INSERT INTO tutorial_reward(slot,xp,combat_complete) VALUES (?,?,0) ON CONFLICT(slot) DO UPDATE SET xp=excluded.xp", params![slot, numbers::threshold(level)]);
            self.run("DELETE FROM level_progression WHERE slot=?", [slot]);
            let power = Power::named(record.power_name());
            if let (Some(now), Some(ever)) = (power.unlocked(level), power.unlocked(numbers::MAX_LEVEL)) {
                for ability in ever.iter().filter(|ability| !now.contains(ability) && !power.starter().contains(ability)) {
                    self.run("DELETE FROM known_ability WHERE slot=? AND ability=?", params![slot, ability]);
                    self.run("DELETE FROM tray WHERE slot=? AND ability=?", params![slot, ability]);
                }
            }
            self.sync_level(slot)?;
            self.fill_pools(slot, level);
            Ok(())
        })
    }

    /// (ever given, not spent yet)
    pub fn skill_points(&self) -> (i64, i64) {
        self.one("SELECT credited,unspent FROM level_progression WHERE slot=?", [self.slot()]).unwrap_or((0, 0))
    }

    pub fn rewards(&self) -> Rewards {
        self.one::<(i64, i64)>("SELECT xp,combat_complete FROM tutorial_reward WHERE slot=?", [self.slot()]).map_or(Rewards::default(), |r| Rewards { xp: r.0, combat_complete: r.1 != 0 })
    }

    /// Experience, and everything a new level brings. Inside the caller's `all`.
    pub fn credit_xp(&self, slot: i64, amount: i64) -> Maybe<()> {
        if !(1..=1_000_000).contains(&amount) {
            return no("not an amount of experience");
        }
        self.run("INSERT INTO tutorial_reward(slot,xp,combat_complete) VALUES (?,?,0) ON CONFLICT(slot) DO UPDATE SET xp=xp+excluded.xp", params![slot, amount]);
        self.sync_level(slot)
    }

    pub fn add_xp(&self, amount: i64) -> Maybe<Rewards> {
        let slot = self.slot();
        self.all(|| self.credit_xp(slot, amount))?;
        Ok(self.rewards())
    }

    pub fn set_combat_complete(&self, complete: bool) -> Rewards {
        self.run("INSERT INTO tutorial_reward(slot,xp,combat_complete) VALUES (?,0,?) ON CONFLICT(slot) DO UPDATE SET combat_complete=excluded.combat_complete", params![self.slot(), complete as i64]);
        self.rewards()
    }

    // ---- the tutorial's first door

    pub fn debris(&self) -> i64 {
        self.one::<(i64,)>("SELECT debris FROM tutorial_progress WHERE slot=?", [self.slot()]).map_or(0, |r| r.0)
    }

    pub fn set_debris(&self, mask: i64) {
        if (0..8).contains(&mask) {
            self.run("INSERT OR REPLACE INTO tutorial_progress VALUES (?,?)", params![self.slot(), mask]);
        }
    }

    pub fn stage(&self) -> i64 {
        self.one::<(i64,)>("SELECT stage FROM tutorial_stage WHERE slot=?", [self.slot()]).map_or(0, |r| r.0)
    }

    pub fn set_stage(&self, stage: i64) {
        if (0..=3).contains(&stage) {
            self.run("INSERT OR REPLACE INTO tutorial_stage VALUES (?,?)", params![self.slot(), stage]);
        }
    }

    /// Adds broken pieces of the first door; all three broken moves the tutorial on. (before, after, stage)
    pub fn hit_debris(&self, hits: i64) -> (i64, i64, i64) {
        let slot = self.slot();
        self.all(|| {
            let (stage, before) = (self.stage(), self.debris());
            if stage != 2 {
                return Ok((before, before, stage));
            }
            let after = before | (hits & 7);
            if after != before {
                self.run("INSERT OR REPLACE INTO tutorial_progress VALUES (?,?)", params![slot, after]);
            }
            if after == 7 {
                self.run("INSERT OR REPLACE INTO tutorial_stage VALUES (?,3)", [slot]);
            }
            Ok((before, after, if after == 7 { 3 } else { stage }))
        })
        .unwrap_or((0, 0, 0))
    }

    // ---- things that can be hurt

    /// The health of something in the world, as this hero sees it. Unhurt things are not kept.
    pub fn actor_health(&self, actor: i64, maximum: i64) -> Pool {
        self.one::<(i64, i64)>("SELECT current,maximum FROM tutorial_actor WHERE slot=? AND actor=?", params![self.slot(), actor]).map_or(Pool { current: maximum, maximum }, |r| Pool { current: r.0, maximum: r.1 })
    }

    pub fn set_actor_health(&self, actor: i64, current: i64, maximum: i64) {
        if actor >= 0 && (0..=maximum).contains(&current) && maximum > 0 {
            self.run("INSERT OR REPLACE INTO tutorial_actor VALUES (?,?,?,?)", params![self.slot(), actor, current, maximum]);
        }
    }

    // ---- abilities

    pub fn ready_at(&self, ability: u32) -> f64 {
        self.one::<(f64,)>("SELECT ready_at FROM ability_cooldown WHERE slot=? AND ability=?", params![self.slot(), ability]).map_or(0., |r| r.0)
    }

    pub fn set_ready_at(&self, ability: u32, ready_at: f64) {
        if ready_at >= 0. {
            self.run("INSERT OR REPLACE INTO ability_cooldown VALUES (?,?,?)", params![self.slot(), ability, ready_at]);
        }
    }

    pub fn queue_cast(&self, cast: &Cast, now: Option<f64>) {
        if cast.primary.is_empty() || cast.primary.len() > 0x1000 || cast.secondary.len() > 0x1000 || cast.actor < 0 {
            return;
        }
        let [x, y, z] = cast.vector;
        self.run("INSERT INTO tutorial_cast(slot,created,ability,actor,x,y,z,primary_asset,secondary_asset) VALUES (?,?,?,?,?,?,?,?,?)",
                 params![self.slot(), now.unwrap_or_else(clock::now), cast.ability, cast.actor, x, y, z, cast.primary, cast.secondary]);
    }

    /// The casts waiting to be shown, oldest first. Ones nobody fetched for five seconds are dropped.
    pub fn pop_casts(&self, now: Option<f64>) -> Vec<Cast> {
        let slot = self.slot();
        self.all(|| {
            self.run("DELETE FROM tutorial_cast WHERE slot=? AND created<?", params![slot, now.unwrap_or_else(clock::now) - 5.]);
            type Row = (i64, u32, i64, u32, u32, u32, Vec<u8>, Vec<u8>);
            let rows: Vec<Row> = self.rows("SELECT id,ability,actor,x,y,z,primary_asset,secondary_asset FROM tutorial_cast WHERE slot=? ORDER BY id LIMIT 16", [slot]);
            for row in &rows {
                self.run("DELETE FROM tutorial_cast WHERE id=?", [row.0]);
            }
            Ok(rows.into_iter().map(|r| Cast { ability: r.1, actor: r.2, vector: [r.3, r.4, r.5], primary: r.6, secondary: r.7 }).collect())
        })
        .unwrap_or_default()
    }

    pub fn learned(&self) -> Vec<u32> {
        self.rows::<(u32,)>("SELECT ability FROM known_ability WHERE slot=? ORDER BY ability", [self.slot()]).into_iter().map(|r| r.0).collect()
    }

    pub fn learn(&self, ability: u32) {
        self.run("INSERT OR IGNORE INTO known_ability VALUES (?,?)", params![self.slot(), ability]);
    }

    /// The ability bar: (place, ability), in no order.
    pub fn tray(&self) -> Vec<(i64, u32)> {
        self.rows("SELECT position,ability FROM tray WHERE slot=?", [self.slot()])
    }

    pub fn set_tray(&self, slot: i64, abilities: &[u32]) {
        let _ = self.all(|| {
            self.run("DELETE FROM tray WHERE slot=?", [slot]);
            for (position, ability) in abilities.iter().enumerate() {
                self.run("INSERT INTO tray VALUES (?,?,?)", params![slot, position as i64, ability]);
            }
            Ok(())
        });
    }

    /// (now, full)
    pub fn supercharge(&self) -> (i64, i64) {
        (self.one::<(i64,)>("SELECT current FROM supercharge WHERE slot=?", [self.slot()]).map_or(0, |r| r.0).clamp(0, FULL_SUPERCHARGE), FULL_SUPERCHARGE)
    }

    pub fn gain_supercharge(&self, slot: i64, amount: i64) {
        if amount != 0 {
            self.run("INSERT OR REPLACE INTO supercharge VALUES (?,?)", params![slot, (self.supercharge().0 + amount).min(FULL_SUPERCHARGE)]);
        }
    }

    // ---- where the hero is, health and power

    pub fn location(&self) -> Option<Location> {
        let r: (Vec<u8>, u32, u32, u32, u32, u32, u32) = self.one("SELECT map,x,y,z,fx,fy,fz FROM location WHERE slot=?", [self.slot()])?;
        let location = Location { map: r.0, at: [r.1, r.2, r.3], facing: [r.4, r.5, r.6] };
        location.valid().then_some(location)
    }

    pub fn save_location(&self, location: &Location) {
        if location.valid() {
            let ([x, y, z], [fx, fy, fz]) = (location.at, location.facing);
            self.run("INSERT OR REPLACE INTO location (slot,map,x,y,z,fx,fy,fz) VALUES (?,?,?,?,?,?,?,?)", params![self.slot(), location.map, x, y, z, fx, fy, fz]);
        }
    }

    pub fn power(&self) -> Pool {
        self.one::<(i64, i64)>("SELECT current,maximum FROM power WHERE slot=?", [self.slot()]).map_or(Pool { current: OLD_POWER, maximum: OLD_POWER }, |r| Pool { current: r.0, maximum: r.1 })
    }

    pub fn save_power(&self, pool: Pool) {
        if (0..=pool.maximum).contains(&pool.current) && pool.maximum > 0 {
            self.run("INSERT OR REPLACE INTO power VALUES (?,?,?)", params![self.slot(), pool.current, pool.maximum]);
        }
    }

    pub fn restore_power(&self, amount: i64) -> Pool {
        let pool = self.power();
        self.save_power(Pool { current: (pool.current + amount.max(0)).min(pool.maximum), ..pool });
        self.power()
    }

    /// Power comes back by the second, at most thirty seconds' worth at once (a server that was off doesn't refill a bar by itself).
    pub fn regenerate_power(&self, now: f64) -> Pool {
        let slot = self.slot();
        self.all(|| {
            let pool = self.power();
            let Some((updated,)) = self.one::<(f64,)>("SELECT updated FROM power_regen WHERE slot=?", [slot]).filter(|r| now >= r.0) else {
                self.run("INSERT OR REPLACE INTO power_regen VALUES (?,?)", params![slot, now]);
                return Ok(pool);
            };
            let steps = (now - updated) as i64;
            if steps == 0 {
                return Ok(pool);
            }
            let rate = ((pool.maximum as f64 * numbers::combat("power_per_second")) as i64).max(1);
            let current = (pool.current + steps.min(30) * rate).min(pool.maximum);
            self.run("INSERT OR REPLACE INTO power VALUES (?,?,?)", params![slot, current, pool.maximum]);
            self.run("UPDATE power_regen SET updated=? WHERE slot=?", params![updated + steps as f64, slot]);
            Ok(Pool { current, maximum: pool.maximum })
        })
        .unwrap_or(Pool { current: 0, maximum: 1 })
    }

    /// The hero was hit: for a while health comes back slowly. Inside the caller's `all`.
    pub fn note_hurt(&self, slot: i64, now: f64) {
        self.run("INSERT OR REPLACE INTO health_regen VALUES (?,?,?)", params![slot, now, now]);
    }

    /// Health for the whole seconds since the last call. A hero that is down stays down.
    pub fn regenerate_health(&self, now: f64) {
        let slot = self.slot();
        let last = || self.one::<(f64, f64)>("SELECT updated,hurt FROM health_regen WHERE slot=?", [slot]);
        if last().is_some_and(|r| r.0 <= now && now < r.0 + 1.) {
            return;
        }
        let _ = self.all(|| {
            let Some((updated, hurt)) = last().filter(|r| now >= r.0) else {
                self.run("INSERT OR REPLACE INTO health_regen VALUES (?,?,?)", params![slot, now, last().map_or(0., |r| r.1)]);
                return Ok(());
            };
            let steps = (now - updated) as i64;
            let fighting = now - hurt < numbers::combat("combat_seconds");
            let share = numbers::combat(if fighting { "health_per_second_in_combat" } else { "health_per_second" });
            let each = ((self.vitals().maximum as f64 * share) as i64).max(1);
            self.run("UPDATE vitals SET current=min(maximum,current+?) WHERE slot=? AND current>0", params![steps.min(30) * each, slot]);
            self.run("UPDATE health_regen SET updated=? WHERE slot=?", params![updated + steps as f64, slot]);
            Ok(())
        });
    }

    pub fn vitals(&self) -> Pool {
        self.one::<(i64, i64)>("SELECT current,maximum FROM vitals WHERE slot=?", [self.slot()]).map_or(Pool { current: 100, maximum: 100 }, |r| Pool { current: r.0, maximum: r.1 })
    }

    pub fn save_vitals(&self, vitals: Pool) {
        if !(0..=vitals.maximum).contains(&vitals.current) || vitals.maximum == 0 {
            return;
        }
        let slot = self.slot();
        let _ = self.all(|| {
            self.run("INSERT OR REPLACE INTO vitals VALUES (?,?,?)", params![slot, vitals.current, vitals.maximum]);
            if vitals.current == 0 {
                self.run("DELETE FROM hope_combo WHERE slot=?", [slot]);
            }
            Ok(())
        });
    }
}

impl Location {
    pub fn valid(&self) -> bool {
        self.at.iter().all(|bits| f32::from_bits(*bits).is_finite()) && !self.map.is_empty() && self.map.len() <= 0x1000 && crate::facing::valid(self.facing)
    }
}
