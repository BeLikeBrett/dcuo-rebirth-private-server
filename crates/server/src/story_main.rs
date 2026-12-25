//! One map's story on the game server: it sees when the next step begins, tells the game the new objective, opens the
//! doors, sends the hints, pays what a step pays and shows the way out. The area's own server does the rest (who
//! stands where, who fights); the two meet in the player file.
use crate::areas::Areas;
use crate::conn::Conn;
use crate::holds::{self, Hold};
use crate::store::{Location, Store};
use crate::story_script::Story;
use crate::world_dist::dist;
use crate::world_script::Script;
use crate::{avatar, clock, instance_story, scene, ship_story, wire, zone};
use rusqlite::params;

/// The part of the hero that holds its objectives.
const OBJECTIVES: i32 = 54;
/// Seconds after a map has loaded before the game is told how the story stands. Told earlier, a game that is still
/// loading dropped the door changes and the doors stayed shut.
const SETTLE: f64 = 3.;

/// A map with a story, as it was baked.
pub struct Scene {
    pub map: Vec<u8>,
    pub ship: bool,
    pub script: Script,
    pub story: Story,
}

impl Scene {
    /// The step from which the story is told to the end.
    pub fn last(&self) -> i64 {
        if self.ship { ship_story::EXIT_STEP } else { self.story.steps.len() as i64 - 1 }
    }

    pub fn step(&self, store: &Store) -> i64 {
        scene::current_step(store, &self.script.prefix)
    }

    pub fn set_step(&self, store: &Store, step: i64) {
        store.run(&format!("INSERT OR REPLACE INTO {}_step VALUES (?,?,?)", self.script.prefix), params![store.slot(), step, clock::now()]);
    }
}

/// What one game has been told of one story. Forgotten when the hero is sent to another map.
#[derive(Default)]
pub struct Told {
    step: Option<i64>,
    ready_at: Option<f64>,
    /// The first step's people were put on the map.
    started: bool,
    left: bool,
    /// Since when the hero has been standing at the ship's way out.
    at_exit: Option<f64>,
}

pub struct Main {
    /// Door changes still to come: (when, the message).
    pending: Vec<(f64, Vec<u8>)>,
    /// An instance has its own things to use.
    pub holds: Option<holds::Main>,
}

pub fn place(location: &Location) -> [f64; 3] {
    location.at.map(|bits| f64::from(f32::from_bits(bits)))
}

impl Main {
    pub fn new(holds: Option<holds::Main>) -> Self {
        Self { pending: Vec::new(), holds }
    }

    /// Drops what was still waiting to be sent.
    pub fn clear(&mut self) {
        self.pending.clear();
        if let Some(holds) = &mut self.holds {
            holds.clear();
        }
    }

    /// The use button was held to the end at something of this map.
    pub fn used(store: &Store, scene: &Scene) {
        store.run(&format!("INSERT OR REPLACE INTO {}_interact VALUES (?,?)", scene.script.prefix), params![store.slot(), clock::now()]);
    }

    /// `paid`: a mission of the journal pays for finishing this instance, so the instance itself does not.
    pub fn tick(&mut self, store: &Store, scene: &Scene, conn: &mut Conn, told: &mut Told, areas: &Areas, paid: bool) -> Vec<Vec<u8>> {
        let Some(location) = store.location().filter(|location| location.map == scene.map) else { return Vec::new() };
        let (now, player, hero) = (clock::now(), place(&location), avatar::key(&store.character(2)));
        let (script, steps) = (&scene.script, &scene.story.steps);
        let mut step = scene.step(store);
        if !scene.ship && step == 0 && !told.started {
            told.started = true;
            script.activate(store, 0);
        }
        let next = step + 1;
        let begins = match steps.get(next as usize) {
            // The ship's first steps are the stages of its first room.
            Some(_) if scene.ship => next >= 4 && ship_story::begins(store, script, next, player),
            Some(row) => row.rule.as_ref().is_some_and(|rule| instance_story::begins(store, script, rule, player)),
            None => false,
        };
        if begins {
            scene.set_step(store, next);
            step = next;
            eprintln!("    {} step {step}", script.prefix);
        }
        let mut out = Vec::new();
        if conn.ready {
            told.ready_at.get_or_insert(now + SETTLE);
        }
        let pays = |step: i64| match scene.ship {
            true => ship_story::pays(step),
            false => steps.get(step as usize).map(|row| if row.xp != 0 || step != scene.last() || paid { row.xp } else { scene.story.completion_xp }).filter(|xp| *xp != 0),
        };
        let caught_up = told.step.is_some_and(|sent| sent >= step);
        if !caught_up && (told.step.is_some() || told.ready_at.is_some_and(|at| now >= at)) {
            for reached in told.step.map_or(0, |sent| sent + 1)..=step {
                let Some(row) = steps.get(reached as usize) else { continue };
                // A game that just came gets every door change so far at once.
                self.pending.extend(row.doors.iter().map(|door| (now + if told.step.is_some() { door.delay } else { 0. }, door.wire.clone())));
                script.activate(store, reached);
                if told.step.is_some() {
                    out.push(avatar::change(hero, OBJECTIVES, row.objective.clone()));
                }
                if let Some(xp) = pays(reached) {
                    if reward(store, &script.prefix, reached, xp) {
                        eprintln!("    {} objective XP +{xp}", script.prefix);
                    }
                }
            }
            if told.step.is_none() {
                // It needs the objectives as they stand, not every finished one of their history.
                out.extend(steps.get(step as usize).map(|row| avatar::change(hero, OBJECTIVES, row.snapshot.clone())));
            }
            told.step = Some(step);
        }
        // Hints wait for the loaded map like the objectives.
        if told.step.is_some_and(|sent| sent >= step) {
            out.extend(guidance(store, scene, step));
        }
        let (due, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.pending).into_iter().partition(|(at, _)| *at <= now);
        self.pending = later;
        out.extend(due.into_iter().map(|(_, wire)| wire));
        let mut used: Option<Hold> = None;
        if let Some(holds) = &mut self.holds {
            let (sends, full) = holds.tick();
            out.extend(sends);
            for hold in full {
                Self::used(store, scene);
                used = hold;
            }
        }
        if step < scene.last() || told.left {
            return out;
        }
        let (leaves, to) = match &scene.story.exit {
            _ if scene.ship => (ship_story::leaves(store, player, &mut told.at_exit), ship_story::SAFEHOUSE),
            Some(exit) => (used.is_some_and(|hold| dist(hold.at, exit.at) <= exit.radius), exit.to.as_bytes()),
            None => (false, &[][..]),
        };
        if leaves {
            if scene.ship && reward(store, &script.prefix, ship_story::EXIT_STEP + 1, ship_story::EXIT_XP) {
                eprintln!("    ship exit XP +{}", ship_story::EXIT_XP);
            }
            match areas.open(to) {
                Some(area) => {
                    areas.enter(store, conn, area, None);
                    out.push(wire::message(zone::BEGIN, &areas.list[area].begin));
                }
                None => eprintln!("    the way out of {} leads to a map that is not loaded", script.prefix),
            }
            told.left = true;
            eprintln!("    left {}", script.prefix);
        }
        out
    }
}

/// Pays for a step once. The claim and the experience are saved together.
fn reward(store: &Store, prefix: &str, step: i64, xp: i64) -> bool {
    let slot = store.slot();
    store.all(|| {
        let new = store.run(&format!("INSERT OR IGNORE INTO {prefix}_reward VALUES (?,?)"), params![slot, step]) == 1;
        if new {
            store.credit_xp(slot, xp)?;
        }
        Ok(new)
    }).unwrap_or(false)
}

/// The hints that are due now. What a step brings is written into the player file with its moment, so nothing is
/// lost when the game or the server goes away in between, and nothing comes twice.
fn guidance(store: &Store, scene: &Scene, step: i64) -> Vec<Vec<u8>> {
    let (slot, now, prefix) = (store.slot(), clock::now(), &scene.script.prefix);
    let record = store.character(2);
    let power = String::from_utf8_lossy(record.power_name()).into_owned();
    store.all(|| {
        let guided = store.one::<(i64,)>(&format!("SELECT step FROM {prefix}_guided WHERE slot=?"), [slot]).map_or(-1, |row| row.0);
        for reached in guided + 1..=step {
            let lines = scene.story.steps.get(reached as usize).map_or(&[][..], |row| &row.guidance);
            for (line, hint) in lines.iter().enumerate() {
                let wire = match &hint.others {
                    Some(others) if power != "Fire" => match others.get(&power) {
                        Some(Some(wire)) => wire,
                        _ => continue,
                    },
                    _ => &hint.wire,
                };
                // What an earlier step would have said later is said now.
                let due = now + if reached == step { hint.delay } else { 0. };
                store.run(&format!("INSERT OR IGNORE INTO {prefix}_guidance_pending VALUES (?,?,?,?,?)"), params![slot, reached, line as i64, due, wire]);
            }
        }
        if guided < step {
            store.run(&format!("INSERT OR REPLACE INTO {prefix}_guided VALUES (?,?)"), params![slot, step]);
        }
        let due = store.rows::<(Vec<u8>,)>(&format!("SELECT wire FROM {prefix}_guidance_pending WHERE slot=? AND due<=? ORDER BY due,step,line"), params![slot, now]);
        store.run(&format!("DELETE FROM {prefix}_guidance_pending WHERE slot=? AND due<=?"), params![slot, now]);
        Ok(due.into_iter().map(|row| row.0).collect())
    }).unwrap_or_default()
}
