//! What only instances have: friends who walk along as the story goes on (Flash from his cell to the arena, then to
//! the teleporter), and doors, lifts and consoles that change when the official server changed them.
use crate::conn::Conn;
use crate::interest::Change;
use crate::store::Store;
use crate::world_dist::dist;
use crate::world_push::{asked, tick_of, Seen};
use crate::world_script::{Script, ALIVE};
use crate::{clock, entity};
use std::collections::HashSet;

/// Metres a second. Flash was faster; this is a walk one can follow.
const ESCORT_SPEED: f64 = 7.;
/// A door changes when the hero is this near to where the recorded player stood.
const NEAR: f64 = 15.;
/// Seconds after the game asked for the clock: what is sent while the map loads is dropped.
const SETTLE: f64 = 3.;
/// Parts that make a thing usable. They only wait for their step, not for the hero to come near.
const USABLE: [i32; 2] = [25, 41];
const MOST_AT_ONCE: usize = 64;

#[derive(Default)]
pub struct Shown {
    escort_last: Option<f64>,
    escort_moving: HashSet<i64>,
    objects_at: Option<f64>,
    objects_sent: HashSet<usize>,
}

/// Friends go to where they stood at the end of the current step, in straight lines. The zig-zags of a fight within
/// a step are left out.
pub fn escorts(store: &Store, script: &Script, seen: &mut Seen, frame: i64) -> Vec<Change> {
    let walkers: Vec<_> = script.people.iter().filter(|person| !person.path.is_empty() && seen.sent.contains(&person.ordinal)).collect();
    if walkers.is_empty() {
        return Vec::new();
    }
    let now = clock::now();
    let passed = (now - seen.instance.escort_last.unwrap_or(now)).min(0.5);
    seen.instance.escort_last = Some(now);
    let (step, rows) = (script.step(store), script.rows(store));
    let mut out = Vec::new();
    for person in walkers {
        let row = rows.iter().find(|row| row.ordinal == person.ordinal && row.state == ALIVE);
        let (Some(row), Some(goal)) = (row, person.path.iter().rev().find(|leg| leg.step <= step).map(|leg| leg.at)) else { continue };
        let gap = dist(row.at, goal);
        if gap < 0.3 {
            // There: say so, or the game keeps walking it on.
            if seen.instance.escort_moving.remove(&person.ordinal) {
                out.push(entity::moved(person.key, goal, [0.; 3], frame));
            }
            continue;
        }
        let stride = (ESCORT_SPEED * passed).min(gap);
        let unit = [0, 1, 2].map(|i| (goal[i] - row.at[i]) / gap);
        let at = [0, 1, 2].map(|i| row.at[i] + unit[i] * stride);
        script.set(store, person.ordinal, at, ALIVE, 0.);
        seen.instance.escort_moving.insert(person.ordinal);
        out.push(entity::moved(person.key, at, unit.map(|u| u * ESCORT_SPEED), frame));
    }
    out
}

/// Recorded changes to doors and the like. One is due once its step is reached and the hero is near where the
/// recorded player stood; everything of earlier steps is due at once. For each thing the recorded order is kept.
pub fn objects(store: &Store, script: &Script, conn: &Conn, seen: &mut Seen, player: [f64; 3]) -> Vec<Vec<u8>> {
    if script.objects.is_empty() || !asked(conn) {
        return Vec::new();
    }
    let now = clock::now();
    if now < *seen.instance.objects_at.get_or_insert(now + SETTLE) {
        return Vec::new();
    }
    let step = script.step(store);
    let (mut blocked, mut out) = (HashSet::new(), Vec::new());
    for (index, object) in script.objects.iter().enumerate() {
        if seen.instance.objects_sent.contains(&index) {
            continue;
        }
        let near = || object.part.is_none_or(|part| USABLE.contains(&part)) || object.near.is_some_and(|near| dist(player, near) <= NEAR);
        let due = object.step < step || (object.step == step && near());
        if blocked.contains(&object.key) || !due {
            blocked.insert(object.key);
            continue;
        }
        seen.instance.objects_sent.insert(index);
        // A person: ours has another number than the recorded one.
        let ours = script.recorded.iter().find(|recorded| u64::from(recorded.0) == object.key & 0xffff_ffff).and_then(|recorded| script.person(recorded.1));
        let key = ours.map_or(object.key, |person| person.key);
        let Some(part) = object.part else {
            out.push(entity::gone(key, tick_of(conn)));
            continue;
        };
        out.push(entity::change(&Change { key, part, data: object.data.clone() }));
        // Counted after a change only, so a frame can end one over.
        if out.len() >= MOST_AT_ONCE {
            break;
        }
    }
    out
}
