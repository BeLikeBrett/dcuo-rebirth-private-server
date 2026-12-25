//! What the people of a map do, ten times a second: appear, come for the hero, spread out around it, hit it, fall,
//! lie there for a while and are gone. The ship, the instances and the city all run on this. The hero's own hits
//! happen on the game server; this side reads them from the player file and tells the game what they looked like.
use crate::conn::Conn;
use crate::interest::Change;
use crate::replay::WORLD_CLOCK;
use crate::store::Store;
use crate::world_dist::{dist, flat};
use crate::world_script::{health, Person, Row, Script, ALIVE, DEAD, REMOVED};
use crate::{avatar, city, clock, entity, entity_hurt, entity_report, holds, powers};
use rusqlite::types::Value;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Metres from which a wave of the story comes for the hero.
const WAVE_AGGRO: f64 = 120.;
/// How close they come.
const STOP: f64 = 2.2;
/// Metres a second.
const SPEED: f64 = 5.5;
/// What hovers above drops to the hero's floor at this speed.
const DROP_SPEED: f64 = 14.;
/// Seconds between two hits of the same enemy.
const HIT_EVERY: f64 = 2.;
/// How a Hope finisher throws what it beats.
const FLING_SPEED: f64 = 11.;
const FLING_TIME: f64 = 0.45;
/// A power coupling takes the force field's emitter beside it along.
const COUPLING: i64 = 120;
const EMITTER: i64 = 499;

/// Somebody who can be hit right now.
#[derive(Clone, serde::Deserialize)]
pub struct Standing {
    pub ordinal: i64,
    pub key: u64,
    #[serde(deserialize_with = "crate::world_script::place")]
    pub at: [f64; 3],
    pub current: i64,
    #[serde(rename = "max")]
    pub maximum: i64,
}

/// What one game has been told so far, and what is going on around its hero.
#[derive(Default)]
pub struct Seen {
    pub props_ready: bool,
    /// Who the game knows of.
    pub sent: HashSet<i64>,
    /// Thrown bodies, and when each comes to rest.
    pub flung: HashMap<i64, f64>,
    pub moving: HashSet<i64>,
    /// Each enemy's own place around the hero, as an angle.
    pub spots: HashMap<i64, f64>,
    pub hit: HashMap<i64, f64>,
    pub changes_done: HashSet<usize>,
    /// The last of the hero's hits the game was told about. None: nothing yet, and what happened before is not told.
    pub combat_seen: Option<i64>,
    pub health_sent: HashMap<i64, i64>,
    pub activated: bool,
    pub hold: crate::area_holds::Shown,
    pub casts: crate::entity_cast::Shown,
    pub instance: crate::instance::Shown,
    pub city: city::Shown,
    pub ship: crate::ship::Shown,
}

pub struct Push {
    pub store: Rc<Store>,
    pub script: Script,
    /// Those the map itself has standing there, who can be hit all the same.
    pub standing: Vec<Standing>,
    pub city: bool,
    last: f64,
}

/// The game has asked this area for its clock, so it has what stands here.
pub fn asked(conn: &Conn) -> bool {
    conn.served.get(&WORLD_CLOCK).is_some_and(|&times| times > 0)
}

/// The area's clock for this game: thirty ticks a second from what it was first told. 0 before that.
pub fn tick_of(conn: &Conn) -> i64 {
    conn.anchor.map_or(0, |(base, since, _)| i64::from(base) + ((clock::now() - since) * 30.) as i64)
}

fn frame(conn: &Conn) -> i64 {
    if conn.anchor.is_some() { tick_of(conn) } else { (clock::now() * 30.) as i64 }
}

pub fn is_hope(store: &Store) -> bool {
    store.choices().is_some_and(|choices| choices.power == powers::SETS.hope.creator)
}

impl Push {
    pub fn new(store: Rc<Store>, script: Script, standing: Vec<Standing>, city: bool) -> Self {
        script.ensure(&store);
        Self { store, script, standing, city, last: clock::now() }
    }

    /// Everybody the hero can hit now. The city also lists who is already down, for their health bars.
    pub fn roster(&self) -> Vec<Standing> {
        let (store, script) = (&*self.store, &self.script);
        if self.city {
            let rows = store.rows::<(i64, f64, f64, f64, Option<i64>)>(
                "SELECT npc,x,y,z,current FROM city_npc n LEFT JOIN tutorial_actor a ON a.slot=n.slot AND a.actor=n.npc WHERE n.slot=? AND n.state=?",
                [store.slot(), ALIVE],
            );
            return rows.into_iter().filter_map(|(ordinal, x, y, z, current)| {
                let person = script.person(ordinal).filter(|person| if person.prop { person.target } else { person.hostile() })?;
                Some(Standing { ordinal, key: person.key, at: [x, y, z], current: current.unwrap_or(person.maximum), maximum: person.maximum })
            }).collect();
        }
        let fixed = self.standing.iter().cloned();
        let alive = script.rows(store).into_iter().filter(|row| row.state == ALIVE).filter_map(|row| {
            let person = script.person(row.ordinal).filter(|person| person.hostile() || person.prop)?;
            Some(Standing { ordinal: row.ordinal, key: person.key, at: row.at, current: health(store, person), maximum: person.maximum })
        });
        fixed.chain(alive).collect()
    }

    /// The health bars of everybody who was hit or healed.
    pub fn health(&self, seen: &mut Seen) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        for actor in self.roster() {
            if actor.current != *seen.health_sent.get(&actor.ordinal).unwrap_or(&actor.maximum) {
                out.push(entity::changes(&[entity::health(actor.key, actor.current, actor.maximum)]));
                seen.health_sent.insert(actor.ordinal, actor.current);
            }
        }
        out
    }

    pub fn frame(&self, conn: &Conn) -> i64 {
        frame(conn)
    }

    pub fn tick(&mut self, conn: &Conn, seen: &mut Seen) -> Vec<Vec<u8>> {
        if !asked(conn) {
            return Vec::new();
        }
        let now = clock::now();
        let passed = (now - self.last).min(0.5);
        self.last = now;
        let (store, script) = (&*self.store, &self.script);
        let Some(player) = holds::standing(store) else { return Vec::new() };
        if !seen.props_ready {
            // Things that can be broken are there from the start, also for heroes saved before there were any.
            seen.props_ready = true;
            let _ = store.all(|| {
                script.props().for_each(|prop| script.add(store, prop));
                Ok(())
            });
        }
        let rows = script.rows(store);
        let frame = frame(conn);
        let levels: HashMap<i64, i64> = store.rows::<(i64, i64)>("SELECT actor,current FROM tutorial_actor WHERE slot=?", [store.slot()]).into_iter().collect();
        let still = [0.; 3];
        // Finished commands of any sort, changes of place, and who walked (written to the player file once, at the end).
        let (mut raw, mut changes, mut walked) = (Vec::new(), Vec::new(), Vec::new());
        for row in &rows {
            let Row { ordinal, at: [mut x, mut y, mut z], state, died } = *row;
            let Some(person) = script.person(ordinal).filter(|_| state != REMOVED) else { continue };
            let key = person.key;
            if !seen.sent.contains(&ordinal) {
                if state == ALIVE {
                    raw.push(entity::appears(person, [x, y, z], frame));
                    seen.sent.insert(ordinal);
                }
                continue;
            }
            let no_health = levels.get(&ordinal) == Some(&0);
            if person.prop {
                if state == ALIVE && no_health {
                    script.set(store, ordinal, [x, y, z], REMOVED, now);
                    raw.extend(entity::DYING.iter().map(|&(part, data)| entity::change(&Change { key, part, data: data.to_vec() })));
                    raw.push(entity::gone(key, frame));
                    if person.maximum == COUPLING {
                        self.kill_emitter(person, &rows);
                    }
                }
                continue;
            }
            if state == ALIVE && person.hostile() && no_health {
                if self.city && city::stays(script, store, seen, person, &mut raw, frame) {
                    continue;
                }
                let away = flat([x, y, z], player);
                if is_hope(store) && 0.1 < away && away < 12. {
                    // Hope's last blow throws them: a push outward that ends after a moment.
                    let (ux, uy) = ((x - player[0]) / away, (y - player[1]) / away);
                    (x, y) = (x + ux * FLING_SPEED * FLING_TIME, y + uy * FLING_SPEED * FLING_TIME);
                    seen.flung.insert(ordinal, now + FLING_TIME);
                    changes.push(entity::moved(key, row.at, [ux * FLING_SPEED, uy * FLING_SPEED, 0.], frame));
                } else {
                    changes.push(entity::moved(key, [x, y, z], still, frame));
                }
                script.set(store, ordinal, [x, y, z], DEAD, now);
                if self.city {
                    raw.extend(city::fell(key, frame));
                }
                continue;
            }
            if state == DEAD && seen.flung.get(&ordinal).is_some_and(|&rests| rests <= now) {
                seen.flung.remove(&ordinal);
                changes.push(entity::moved(key, [x, y, z], still, frame));
            }
            if state == DEAD && now - died >= script.lies {
                script.set(store, ordinal, [x, y, z], REMOVED, died);
                raw.push(entity::gone(key, frame));
                continue;
            }
            if state != ALIVE || !person.hostile() {
                continue;
            }
            let gap = flat([x, y, z], player);
            // A wave of the story is sent at the hero; who is placed on the map only minds a hero that comes close.
            let reach = if person.step >= 0 { WAVE_AGGRO } else { script.aggro };
            if gap <= reach && z - player[2] > 6. {
                z = player[2].max(z - DROP_SPEED * passed);
                script.set(store, ordinal, [x, y, z], ALIVE, 0.);
                changes.push(entity::moved(key, [x, y, z], [0., 0., -DROP_SPEED], frame));
                continue;
            }
            if gap > reach || (z - player[2]).abs() > 6. {
                // Out of its sight: back to where it belongs, or the game keeps it running on.
                let way = flat([x, y, z], person.spawn);
                if person.step < 0 && way > 0.3 && (seen.moving.contains(&ordinal) || way > 1.) {
                    let step = (SPEED * passed).min(way);
                    let (ux, uy) = ((person.spawn[0] - x) / way, (person.spawn[1] - y) / way);
                    seen.moving.insert(ordinal);
                    let at = [x + ux * step, y + uy * step, z + (person.spawn[2] - z) * step / way];
                    walked.push((ordinal, at));
                    changes.push(entity::moved(key, at, [ux * SPEED, uy * SPEED, 0.], frame));
                } else if seen.moving.remove(&ordinal) {
                    changes.push(entity::moved(key, [x, y, z], still, frame));
                }
                continue;
            }
            // Each heads for its own place around the hero, fanned out over the side it comes from, instead of all
            // standing inside each other.
            let side = (gap > STOP + 1.5).then(|| (y - player[1]).atan2(x - player[0]));
            if side.is_some() || !seen.spots.contains_key(&ordinal) {
                let fan = (((ordinal * 2).rem_euclid(5) - 2) * 38) as f64;
                seen.spots.insert(ordinal, side.unwrap_or_else(|| (y - player[1]).atan2(x - player[0])) + fan.to_radians());
            }
            let spot = seen.spots[&ordinal];
            let goal = [player[0] + STOP * spot.cos(), player[1] + STOP * spot.sin()];
            let way = dist([x, y], goal);
            if way > 0.3 && (gap > STOP + 0.3 || seen.moving.contains(&ordinal)) {
                let step = (SPEED * passed).min(way);
                let (ux, uy) = ((goal[0] - x) / way, (goal[1] - y) / way);
                (x, y) = (x + ux * step, y + uy * step);
                if script.uneven && (z - player[2]).abs() < 2.5 {
                    z += (player[2] - z) * step / way;
                }
                walked.push((ordinal, [x, y, z]));
                seen.moving.insert(ordinal);
                changes.push(entity::moved(key, [x, y, z], [ux * SPEED, uy * SPEED, 0.], frame));
            } else if seen.moving.remove(&ordinal) {
                // Arrived: say so once, or the game keeps it running past the hero.
                changes.push(entity::moved(key, [x, y, z], still, frame));
            } else if now - seen.hit.get(&ordinal).copied().unwrap_or(0.) >= HIT_EVERY {
                seen.hit.insert(ordinal, now);
                if store.vitals().current > 0 {
                    let (activation, report, damage) = entity_report::attack(person.kind, person.maximum, key, avatar::key(&store.character(2)), frame, player);
                    raw.extend(activation);
                    raw.push(entity_report::applied(report, entity_hurt::receive(store, damage, now).applied));
                    entity_hurt::struck(store, person, now);
                    entity_hurt::reflect(store, person, now);
                }
            }
        }
        if !walked.is_empty() {
            let _ = store.all(|| {
                walked.iter().for_each(|&(ordinal, at)| script.set(store, ordinal, at, ALIVE, 0.));
                Ok(())
            });
        }
        raw.extend(self.hits(seen, frame));
        changes.extend(self.changes_due(seen, &rows));
        let mut out = entity::frames(&raw);
        if !changes.is_empty() {
            out.push(entity::changes(&changes));
        }
        out
    }

    fn kill_emitter(&self, coupling: &Person, rows: &[Row]) {
        let alive = |prop: &&Person| prop.maximum == EMITTER && rows.iter().find(|row| row.ordinal == prop.ordinal).is_none_or(|row| row.state == ALIVE);
        let near = self.script.props().filter(alive).map(|prop| (dist(coupling.spawn, prop.spawn), prop)).filter(|near| near.0 <= 6.);
        if let Some((_, emitter)) = near.reduce(|nearest, next| if next.0 < nearest.0 { next } else { nearest }) {
            self.store.set_actor_health(emitter.ordinal, 0, emitter.maximum);
        }
    }

    /// A report for every hit of the hero's that the game server wrote down since the last tick.
    fn hits(&self, seen: &mut Seen, frame: i64) -> Vec<Vec<u8>> {
        let (store, script) = (&*self.store, &self.script);
        let Some(last) = seen.combat_seen else {
            seen.combat_seen = Some(store.one::<(Option<i64>,)>("SELECT MAX(id) FROM combat_event", ()).and_then(|row| row.0).unwrap_or(0));
            return Vec::new();
        };
        let events = store.rows::<(i64, i64, i64, i64, Value)>("SELECT id,actor,damage,result,ability FROM combat_event WHERE id>? AND slot=? ORDER BY id", [last, store.slot()]);
        let hero = avatar::key(&store.character(2));
        let mut out = Vec::new();
        for (event, actor, damage, result, ability) in events {
            seen.combat_seen = Some(event);
            let ability = match ability {
                Value::Integer(ability) => ability as u32,
                // Lines written by an older server: "dot:" and the ability.
                Value::Text(label) => label.rsplit(':').next().and_then(|tail| tail.parse().ok()).unwrap_or(0),
                _ => 0,
            };
            let (key, at) = match script.person(actor) {
                Some(person) => (person.key, script.rows(store).iter().find(|row| row.ordinal == actor).map_or([0.; 3], |row| row.at)),
                None => match self.roster().into_iter().find(|standing| standing.ordinal == actor) {
                    Some(standing) => (standing.key, standing.at),
                    None => continue,
                },
            };
            out.extend(entity_report::hit(hero, key, damage, result, frame, at, ability));
        }
        out
    }

    /// What the official server changed about things placed on the map as the story went on: once each, for every step
    /// reached, after the thing itself appeared.
    fn changes_due(&self, seen: &mut Seen, rows: &[Row]) -> Vec<Change> {
        let script = &self.script;
        if script.changes.is_empty() {
            return Vec::new();
        }
        let step = script.step(&self.store);
        let mut out = Vec::new();
        for (index, change) in script.changes.iter().enumerate() {
            if seen.changes_done.contains(&index) || change.step > step || !seen.sent.contains(&change.ordinal) {
                continue;
            }
            seen.changes_done.insert(index);
            let there = rows.iter().any(|row| row.ordinal == change.ordinal && row.state != REMOVED);
            if let Some(person) = script.person(change.ordinal).filter(|_| there) {
                out.push(Change { key: person.key, part: change.part, data: change.data.clone() });
            }
        }
        out
    }
}
