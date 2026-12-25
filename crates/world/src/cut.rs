//! Makes the list of an instance (`instance-NAME.json`) from a recording of somebody playing through it, plus a
//! short note written by hand: `dcuo-world instance NOTE.json RECORDING.dcuorec.gz OUT.json`.
//!
//! The recording gives the objectives in order, who stood where and who came in waves, the doors, the hints, the way
//! the player walked and what could be used. The note gives what no recording says: the map, the numbers the
//! instance's people get, which connections of the recording and which seconds of it are the instance (`source`:
//! `game`, `area`, `window`; `dcuo-world look` shows the connections), triggers a person corrected, and the exit.
//! Who is an enemy is worked out: those of a health the player took health from anywhere in the recording.
use crate::content::{floats, HEALTH, HEALTH_MOST, MOVEMENT};
use crate::frames::{commands, Command};
use crate::lists::hexed;
use crate::rec::{self, Message};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use server::codec::Read;
use server::interest::{Appear, Change, FRAME};
use server::part::Part;
use server::wire;
use server::zone::{Input, INPUT};
use std::collections::{BTreeSet, HashMap};
use std::path::Path;

const CHANGES: [u8; 4] = [0x10, 0x05, 0x00, 0x02];
const USE: [u8; 4] = [0x10, 0x0e, 0x00, 0xe2];
const COMMUNICATOR: [u8; 4] = [0x10, 0x0e, 0x00, 0x9f];
const HINT: [u8; 4] = [0x10, 0x0e, 0x02, 0x12];
const DOOR: [u8; 4] = [0x10, 0x0e, 0x01, 0xd4];
/// The parts of a body: who has this one is a player, where the objectives are, what moves or opens, and the two
/// that say whether something can be used.
const PLAYER: i32 = 46;
const OBJECTIVES: i32 = 54;
const MOVER: i32 = 19;
const USABLE: [i32; 2] = [25, 41];
/// The field of the movement part that is the place.
const PLACE: u8 = 22;
/// In a change of what can be used: the ring around something to stand in. The server sends those by its own rules.
const RING: [u8; 3] = [0x1c, 0x12, 0x12];
/// Friends who fight at the hero's side have this much health; they stand in the world and never come as a wave.
const ALLY_HEALTH: u64 = 48290;

#[derive(Deserialize)]
struct Source {
    /// The connection to the game server, and the one to the instance's own area server.
    game: u8,
    area: u8,
    /// From which second of the recording to which.
    window: [f64; 2],
}

#[derive(Deserialize)]
struct Note {
    name: Option<Value>,
    map: Value,
    prefix: Value,
    npc_base: Value,
    prop_base: Value,
    source: Source,
    evidence: Option<Value>,
    trigger_overrides: Option<Value>,
    exit: Option<Value>,
}

/// To so many digits after the point, the nearest: as a person would write the number down.
fn rounded(value: f64, digits: usize) -> f64 {
    format!("{value:.digits$}").parse().unwrap_or(value)
}

fn place(at: [f32; 3]) -> [f64; 3] {
    at.map(|v| rounded(f64::from(v), 2))
}

fn apart(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum::<f64>().sqrt()
}

/// Where the player stood, from a message of the game about its own hero.
fn pose(message: &[u8]) -> Option<[f32; 3]> {
    let input: Input = wire::open(INPUT, message)?;
    let (at, facing) = (input.at.map(f32::from_bits), input.facing.map(f32::from_bits));
    at.iter().chain(&facing).all(|v| v.is_finite()).then_some(at)
}

/// A change to the player's own hero, when the message is one.
fn own_change(message: &[u8]) -> Option<Change> {
    let mut r = Read::new(message.strip_prefix(&CHANGES)?);
    Change::read(&mut r).filter(|_| r.rest.is_empty())
}

/// Places an objective points at. Nobody has read the objective's layout that far, so every three numbers in a row
/// that could be a place on a map are taken for one.
fn waypoints(objective: &[u8]) -> Vec<[f64; 3]> {
    let (mut found, mut at) = (Vec::new(), 0);
    while at + 12 <= objective.len() {
        let on_a_map = |v: f32, most: f32| v.is_finite() && 1.0 < v.abs() && v.abs() < most;
        match floats(&objective[at..]).filter(|&[x, y, z]| on_a_map(x, 2000.0) && on_a_map(y, 2000.0) && on_a_map(z, 500.0)) {
            Some(point) => {
                found.push(place(point));
                at += 12;
            }
            None => at += 1,
        }
    }
    found
}

fn most_health(body: &Appear) -> Option<u64> {
    let most = Part::read(HEALTH, body.part(HEALTH)?)?.get(HEALTH_MOST)?;
    Some(u64::from_be_bytes(most.rest().get(..8)?.try_into().ok()?))
}

/// The place in a movement part, whole or changed.
fn placed(movement: &[u8]) -> Option<[f32; 3]> {
    let fields = Part::read(MOVEMENT, movement)?;
    fields.0.iter().rev().find(|field| field.0 == PLACE).and_then(|field| floats(field.1))
}

struct Step {
    t: f64,
    objective: Vec<u8>,
    player: Option<[f64; 3]>,
    /// Who came as a wave with it.
    spawn: Vec<usize>,
    guidance: Vec<Value>,
    doors: Vec<Value>,
    removed: usize,
    trigger: Value,
}

struct Person {
    key: u64,
    t: f64,
    most: Option<u64>,
    at: Option<[f32; 3]>,
    boot: Vec<u8>,
    gone: Option<f64>,
    damaged: bool,
    hostile: bool,
    /// Where a friend walked: the step that was current, and the place.
    path: Vec<(usize, [f64; 3])>,
}

impl Person {
    fn json(&self) -> Value {
        let mut out = json!({
            "max": self.most, "pos": self.at.map(place), "boot": hexed(&self.boot), "removed_s": self.gone.map(|gone| rounded(gone - self.t, 1)), "damaged": self.damaged,
            "hostile": self.hostile,
        });
        if !self.path.is_empty() {
            out["path"] = self.path.iter().map(|(step, at)| json!({ "step": step, "at": at })).collect();
        }
        out
    }
}

/// The last step that had begun by `t`, and the first when none had.
fn current(steps: &[Step], t: f64) -> usize {
    steps.iter().rposition(|step| step.t <= t).map_or(0, |last| steps.iter().position(|step| step.t == steps[last].t).unwrap_or(last))
}

/// The same for the finished list, whose steps count from the first objective, `offset` seconds into the window.
fn step_at(steps: &[Step], offset: f64, seconds: f64) -> usize {
    steps.iter().rposition(|step| step.t + offset <= seconds).unwrap_or(0)
}

/// The health of everything the player took health from, anywhere in the recording.
fn hit(messages: &[Message]) -> BTreeSet<u64> {
    let (mut own, mut most, mut hits) = (Vec::<(u32, usize)>::new(), HashMap::new(), Vec::new());
    for message in messages.iter().filter(|message| !message.from_game) {
        if let Some(change) = own_change(&message.data) {
            match own.iter_mut().find(|(low, _)| *low == change.key as u32) {
                Some(found) => found.1 += 1,
                None => own.push((change.key as u32, 1)),
            }
        } else if message.data.starts_with(&FRAME) {
            for command in commands(&message.data) {
                match command {
                    Command::Appear(body) => {
                        if let Some(health) = most_health(&body).filter(|&health| health > 0) {
                            most.insert(body.key as u32, health);
                        }
                    }
                    // The sort 4 is healing.
                    Command::Report(report) if report.change.0 != 0 && report.sort != 4 => hits.push((report.blow.source.1 .0 as u32, report.target.1 .0 as u32)),
                    _ => {}
                }
            }
        }
    }
    // The player is whoever the game server wrote most changes about; after a new login it is somebody else again.
    let busiest = own.iter().map(|found| found.1).max().unwrap_or(0);
    let me: Vec<u32> = own.iter().filter(|found| found.1 > 20 || found.1 == busiest).map(|found| found.0).collect();
    hits.iter().filter(|(source, target)| me.contains(source) && !me.contains(target)).filter_map(|(_, target)| most.get(target).copied()).collect()
}

pub fn instance(note: &Path, recording: &Path, out: &Path) -> Result<(), String> {
    let name = note.display();
    let text = std::fs::read(note).map_err(|why| format!("{name}: {why}"))?;
    let note: Note = serde_json::from_slice(&text).map_err(|why| format!("{name}: {why}"))?;
    let (start, end) = (note.source.window[0], note.source.window[1]);
    let messages = rec::read(recording)?.messages;
    let inside = |t: f64| start <= t && t <= end;
    let game: Vec<&Message> = messages.iter().filter(|message| message.connection == note.source.game).collect();
    let area: Vec<&Message> = messages.iter().filter(|message| message.connection == note.source.area && !message.from_game).collect();
    let said: Vec<&Message> = game.iter().copied().filter(|message| !message.from_game).collect();
    let asked: Vec<&Message> = game.iter().copied().filter(|message| message.from_game).collect();
    let poses: Vec<(f64, [f32; 3])> = asked.iter().filter_map(|message| Some((message.seconds, pose(&message.data)?))).collect();
    let stood = |t: f64| poses.iter().take_while(|pose| pose.0 <= t).last().map(|pose| pose.1);

    // The objectives, each a step.
    let mut steps: Vec<Step> = said.iter().filter(|message| inside(message.seconds)).filter_map(|message| {
        let change = own_change(&message.data).filter(|change| change.part == OBJECTIVES)?;
        let player = stood(message.seconds).map(place);
        Some(Step { t: message.seconds, objective: change.data, player, spawn: Vec::new(), guidance: Vec::new(), doors: Vec::new(), removed: 0, trigger: Value::Null })
    }).collect();
    if steps.is_empty() {
        return Err(format!("{name}: connection {} of the recording has no objective between second {start} and {end}.", note.source.game));
    }
    for message in &said {
        let (t, kind) = (message.seconds, message.data.get(..4).unwrap_or(&[]));
        let following = steps.iter().position(|step| step.t > t);
        if kind == DOOR {
            // The official server changes a door a moment before the objective it belongs to: filed under the step
            // before, the door would open one step early.
            let (step, delay) = match following.filter(|&next| steps[next].t - t <= 2.0) {
                Some(next) => (next, 0.0),
                None => {
                    let owner = current(&steps, t);
                    (owner, rounded((t - steps[owner].t).min(5.0), 1))
                }
            };
            steps[step].doors.push(json!({ "wire": hexed(&message.data), "delay": delay }));
        } else if kind == COMMUNICATOR || kind == HINT {
            // A line just before an objective announces it; any other belongs to the current one, after the time
            // it took in the recording (not longer than 20 seconds: a slow player stretched some).
            let found = match following.filter(|&next| steps[next].t - t <= 5.0) {
                Some(next) => Some((next, 0.0)),
                None => steps.iter().any(|step| step.t <= t).then(|| current(&steps, t)).map(|owner| (owner, rounded((t - steps[owner].t).min(20.0), 1))),
            };
            if let Some((step, delay)) = found {
                steps[step].guidance.push(json!({ "wire": hexed(&message.data), "delay": delay }));
            }
        }
    }

    // Everybody who is no player and has health, in the order they came into sight.
    let mut people: Vec<Person> = Vec::new();
    for message in area.iter().filter(|message| message.data.starts_with(&FRAME)) {
        for command in commands(&message.data) {
            match command {
                Command::Appear(body) if !people.iter().any(|person| person.key == body.key) => {
                    if body.part(PLAYER).is_some() || body.part(MOVEMENT).is_none() || body.part(HEALTH).is_none() {
                        continue;
                    }
                    let mut boot = Vec::new();
                    body.write(&mut boot);
                    let at = body.part(MOVEMENT).and_then(placed);
                    people.push(Person { key: body.key, t: message.seconds, most: most_health(&body), at, boot, gone: None, damaged: false, hostile: false, path: Vec::new() });
                }
                Command::Gone(key) => {
                    if let Some(person) = people.iter_mut().find(|person| person.key == key) {
                        person.gone = Some(message.seconds);
                    }
                }
                _ => {}
            }
        }
    }
    let first = steps[0].t;
    for (number, person) in people.iter().enumerate() {
        let owner = current(&steps, person.t + 0.5);
        // A wave appears with the step that starts it. Everybody else stands in the world and was only sent once
        // the player came near.
        if person.t - first >= 5.0 && person.t - steps[owner].t <= 4.0 && person.most != Some(ALLY_HEALTH) {
            steps[owner].spawn.push(number);
        }
    }

    // What made the official server go on to each step, as far as the recording shows.
    for number in 1..steps.len() {
        let t = steps[number].t;
        let removed = people.iter().filter_map(|person| person.gone).filter(|&gone| t - 8.0 <= gone && gone <= t).count();
        let used = asked.iter().any(|message| t - 3.0 <= message.seconds && message.seconds <= t && message.data.starts_with(&USE));
        let player = steps[number].player.map_or(json!([0, 0, 0]), |at| json!(at));
        steps[number].removed = removed;
        steps[number].trigger = if used {
            json!({ "kind": "interact", "at": player, "radius": 4 })
        } else if !steps[number - 1].spawn.is_empty() && removed > 0 {
            json!({ "kind": "defeat", "group": number - 1 })
        } else if removed > 0 {
            json!({ "kind": "destroy", "at": player, "radius": 6 })
        } else {
            json!({ "kind": "position", "at": player, "radius": 6 })
        };
    }
    steps[0].trigger = json!({ "kind": "start" });
    steps.iter_mut().for_each(|step| step.t = rounded(step.t - first, 1));

    // Enemies are those whose own health dropped in the recording, and those nobody touched of a kind the player
    // fought three or more of (a soldier that was run past). One of a kind stays a friend: Flash has as much health
    // as Grodd. The kind has to be one the player hurt: the console that holds Flash loses health by being used.
    let hit = hit(&messages);
    let (mut seen, mut damaged) = (BTreeSet::new(), BTreeSet::new());
    for message in area.iter().filter(|message| inside(message.seconds)).filter(|message| message.data.starts_with(&FRAME)) {
        for command in commands(&message.data) {
            match command {
                Command::Appear(body) => drop(seen.insert(body.key)),
                Command::Change(change) if change.part == HEALTH && seen.contains(&change.key) => drop(damaged.insert(change.key)),
                _ => {}
            }
        }
    }
    let healths: Vec<Option<u64>> = people.iter().map(|person| person.most).collect();
    for person in &mut people {
        person.damaged = damaged.contains(&person.key);
        let many = healths.iter().filter(|&&most| most == person.most).count() >= 3;
        person.hostile = person.most.is_some_and(|most| hit.contains(&most)) && (person.damaged || many);
    }
    let hostile_health: Vec<u64> = healths.iter().flatten().copied().collect::<BTreeSet<u64>>().intersection(&hit).copied().collect();

    // The way the player walked, a point every three metres: a bot can replay the run with it.
    let mut route: Vec<(f64, [f64; 3])> = Vec::new();
    let inside_poses: Vec<(f64, [f32; 3])> = poses.iter().copied().filter(|pose| inside(pose.0)).collect();
    for &(t, at) in &inside_poses {
        if route.last().is_none_or(|last| apart(last.1, at.map(f64::from)) >= 3.0) {
            route.push((rounded(t - start, 1), place(at)));
        }
    }

    // The finished steps count their seconds from the first objective.
    let offset = first - start;
    let uses = asked.iter().filter(|message| inside(message.seconds) && message.data.starts_with(&USE));
    let asks: Vec<(f64, u64)> = uses.filter_map(|message| Some((message.seconds, Read::new(&message.data[4..]).key()?))).collect();
    let just_used = |key: u64, t: f64| asks.iter().any(|&(at, used)| used == key && 0.0 <= t - at && t - at < 5.0);
    let mut parts: HashMap<u64, Vec<i32>> = HashMap::new();
    let (mut updates, mut pose_at) = (Vec::new(), 0);
    for message in area.iter().filter(|message| inside(message.seconds)).filter(|message| message.data.starts_with(&FRAME)) {
        let t = message.seconds;
        for command in commands(&message.data) {
            match command {
                Command::Appear(body) => drop(parts.insert(body.key, body.parts.iter().map(|part| part.0).collect())),
                // Gone for good because it was used (the Devolver blows up).
                Command::Gone(key) if just_used(key, t) => updates.push(json!({ "step": step_at(&steps, offset, t - start + 2.0), "key": key, "iface": null, "near": null, "payload": "" })),
                Command::Change(change) => {
                    let Some(has) = parts.get(&change.key).filter(|has| !has.is_empty() && change.part != MOVEMENT) else {
                        continue;
                    };
                    let person = has.contains(&PLAYER) || has.contains(&MOVEMENT) && has.contains(&HEALTH);
                    let usable = USABLE.contains(&change.part);
                    // Only what moves or opens, and what makes a thing usable or not. Other changes follow from
                    // what the player does, and a replay by the clock would fake them; so would a ring, and what
                    // follows a use.
                    let left_out = if usable {
                        person && !asks.iter().any(|ask| ask.1 == change.key) || change.data.windows(3).any(|bytes| bytes == RING) || just_used(change.key, t)
                    } else {
                        !has.contains(&MOVER) || person
                    };
                    if left_out {
                        continue;
                    }
                    while pose_at + 1 < inside_poses.len() && inside_poses[pose_at + 1].0 <= t {
                        pose_at += 1;
                    }
                    let near = inside_poses.get(pose_at).map_or([0.0; 3], |pose| place(pose.1));
                    // What becomes usable moments before the next objective belongs to that one.
                    let seconds = t - start + if usable { 2.0 } else { 0.0 };
                    updates.push(json!({ "step": step_at(&steps, offset, seconds), "key": change.key, "iface": change.part, "near": near, "payload": hexed(&change.data) }));
                }
                _ => {}
            }
        }
    }

    // Where each friend walked, a point every two metres, with the step that was current: somebody who follows the
    // player (Flash, from his cell to the teleporter) walks the same way here.
    for message in area.iter().filter(|message| inside(message.seconds)).filter(|message| message.data.starts_with(&FRAME)) {
        for command in commands(&message.data) {
            let Command::Change(change) = command else {
                continue;
            };
            let Some(person) = people.iter_mut().find(|person| person.key == change.key && !person.hostile).filter(|_| change.part == MOVEMENT) else {
                continue;
            };
            let Some(at) = placed(&change.data).map(place) else {
                continue;
            };
            let step = step_at(&steps, offset, message.seconds - start);
            match person.path.last_mut() {
                Some(last) if apart(last.1, at) < 2.0 => {
                    if last.0 == step {
                        last.1 = at;
                    }
                }
                _ => person.path.push((step, at)),
            }
        }
    }

    let record = |number: &usize| people[*number].json();
    let waves: BTreeSet<usize> = steps.iter().flat_map(|step| step.spawn.iter().copied()).collect();
    let steps: Vec<Value> = steps.iter().map(|step| {
        let mut out = json!({
            "t": step.t, "objective": hexed(&step.objective), "waypoints": waypoints(&step.objective), "player": step.player.map_or(json!([0, 0, 0]), |at| json!(at)),
            "spawn": step.spawn.iter().map(record).collect::<Vec<_>>(), "guidance": step.guidance, "removed": step.removed, "trigger": step.trigger,
        });
        if !step.doors.is_empty() {
            out["doors"] = json!(step.doors);
        }
        out
    }).collect();
    let mut list = Map::new();
    list.insert("steps".to_string(), json!(steps));
    list.insert("ambient".to_string(), (0..people.len()).filter(|number| !waves.contains(number)).map(|number| record(&number)).collect());
    for (name, value) in [("map", Some(&note.map)), ("prefix", Some(&note.prefix)), ("npc_base", Some(&note.npc_base)), ("prop_base", Some(&note.prop_base))] {
        list.insert(name.to_string(), value.cloned().unwrap_or(Value::Null));
    }
    list.insert("name".to_string(), note.name.clone().unwrap_or_else(|| note.map.clone()));
    list.insert("hostile_health".to_string(), json!(hostile_health));
    list.insert("trigger_overrides".to_string(), note.trigger_overrides.clone().unwrap_or_else(|| json!({})));
    if let Some(exit) = &note.exit {
        list.insert("exit".to_string(), exit.clone());
    }
    list.insert("evidence".to_string(), note.evidence.clone().unwrap_or_else(|| json!("")));
    list.insert("route".to_string(), route.iter().map(|(t, at)| json!({ "t": t, "at": at })).collect());
    list.insert("object_updates".to_string(), json!(updates));
    std::fs::write(out, Value::Object(list).to_string()).map_err(|why| format!("{}: {why}", out.display()))?;
    let friends = people.iter().filter(|person| !person.hostile).count();
    let (steps, people, updates, route) = (steps.len(), people.len(), updates.len(), route.len());
    println!("{steps} steps, {people} people ({friends} of them friends), enemies have health {hostile_health:?}, {updates} changes to things, {route} points of the way");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_rounded_to_the_nearest() {
        // 2.675 is a little less than that as a float, 0.25 is exactly half way: then the even digit wins.
        assert_eq!((rounded(2.675, 2), rounded(0.25, 1), rounded(-0.04, 1)), (2.67, 0.2, -0.0));
    }

    #[test]
    fn places_are_found_in_an_objective() {
        let point: Vec<u8> = [100.0f32, -50.5, 9.9].iter().flat_map(|v| v.to_be_bytes()).collect();
        let objective = [vec![1, 0, 0, 0, 0], point, vec![0; 12]].concat();
        assert_eq!(waypoints(&objective), [[100.0, -50.5, 9.9]]);
    }
}
