//! Hope: this server's own power, a first three abilities of it. A power hits one enemy within reach: the one aimed
//! at, else the nearest enemy, else the nearest thing that can be broken. Pacifying Strike marks who survives it, and
//! Guiding Light heals the hero. On a map without fights the powers still play, as practice: they hit nobody and cost
//! nothing.
//!
//! Combos: after a power, the weapon button (tapped or held, as the combo asks) plays the next move of its chain
//! without more power. A press that comes before the last move is over is kept and played on the beat, so a chain
//! flows without perfect timing. The moves that are a leap or a swing land their hit a moment after they start.
//! The first three powers are in `baked/powers.json`, the moves that follow them in `baked/combat-hope.json`.
use crate::ability::Activate;
use crate::combat::{distance, foe, nearest, Fight};
use crate::hits::{Blow, Change, With};
use crate::scene::Actor;
use crate::store::{Cast, Maybe, No, Store};
use crate::{clock, numbers};
use rusqlite::params;
use serde::Deserialize;

/// A power, or a move of a combo.
#[derive(Deserialize)]
pub struct Move {
    identifier: u32,
    cost: i64,
    cooldown_ms: i64,
    reach: f64,
    damage: i64,
    /// The share of the hero's full health it gives back.
    heal_fraction: f64,
    /// Whoever survives it carries Hope's mark for a while.
    marks: bool,
    caster_fx: Vec<String>,
    /// Seconds until the next button of the combo counts.
    beat: f64,
    /// Seconds until its hit lands; 0: at once.
    impact: f64,
    /// It also hits every enemy this near the hero.
    area: f64,
}

#[derive(Deserialize)]
struct Combo {
    root: u32,
    /// "tap" or "hold" for each move.
    buttons: Vec<String>,
    moves: Vec<Move>,
}

#[derive(Deserialize)]
struct Rules {
    /// Seconds a combo waits for its next button.
    window: f64,
    least_between: f64,
    mark_seconds: f64,
    /// The weapon moves that count as the tapped and the held button, and the ranged ones that end a combo.
    taps: Vec<u32>,
    holds: Vec<u32>,
    ranged: Vec<u32>,
    combos: Vec<Combo>,
}

#[derive(Deserialize)]
struct Set {
    powers: Vec<Move>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Sets {
    hope: Set,
}

world! {
    static SETS: Sets = "baked/powers.json";
    static RULES: Rules = "baked/combat-hope.json";
}

fn power(ability: u32) -> Option<&'static Move> {
    SETS.hope.powers.iter().find(|power| power.identifier == ability)
}

fn combo(root: i64) -> Option<&'static Combo> {
    RULES.combos.iter().find(|combo| i64::from(combo.root) == root)
}

/// How far a combo has come, as the player file keeps it.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    /// The power that began it.
    root: i64,
    /// Which of its moves comes next.
    stage: i64,
    started: f64,
    updated: f64,
    target: i64,
    last_frame: i64,
}

/// A combo begins (`expected` is None) or goes on from exactly the state that was seen.
pub struct Step {
    expected: Option<State>,
    root: i64,
    now: f64,
    target: i64,
    /// The game's count of frames at the press: the same press never counts twice.
    frame: i32,
}

fn snapshot(store: &Store, slot: i64) -> Option<State> {
    store.one::<(i64, i64, f64, f64, i64, i64)>("SELECT root,stage,started,updated,target,last_frame FROM hope_combo WHERE slot=?", [slot]).map(|(root, stage, started, updated, target, last_frame)| State { root, stage, started, updated, target, last_frame })
}

fn open(state: &State, now: f64) -> bool {
    state.updated <= now && now <= state.updated + RULES.window
}

/// The frame count goes round after four billion.
fn newer(frame: i32, previous: i64) -> bool {
    (1..0x8000_0000).contains(&(i64::from(frame).wrapping_sub(previous) as u32))
}

/// Ends the combo that was seen. One that began since is left alone.
fn cancel(store: &Store, seen: &State) {
    let slot = store.slot();
    let _ = store.all(|| {
        if snapshot(store, slot).as_ref() == Some(seen) {
            store.run("DELETE FROM hope_combo WHERE slot=?", [slot]);
        }
        Ok(())
    });
}

/// Inside the cast's `all`: the combo must still be what the press was judged by, and the press in time and new.
pub fn before_cast(store: &Store, slot: i64, step: &Step) -> Maybe<()> {
    let Some(state) = &step.expected else { return Ok(()) };
    if snapshot(store, slot).as_ref() != Some(state) || !open(state, step.now) || step.now - state.updated < RULES.least_between - 1e-9 || !newer(step.frame, state.last_frame) {
        return Err(No::Cooldown);
    }
    Ok(())
}

/// Inside the cast's `all`: the heal, the marks, and what the cast came to (the area's server shows it).
pub fn after_cast(store: &Store, slot: i64, power: &Move, now: f64, changes: &[Change]) {
    let health = store.vitals();
    let healed = if health.current > 0 { (health.maximum - health.current).min(numbers::round(health.maximum as f64 * power.heal_fraction)) } else { 0 };
    if healed != 0 {
        store.run("INSERT OR REPLACE INTO vitals VALUES (?,?,?)", params![slot, health.current + healed, health.maximum]);
    }
    if power.marks {
        for change in changes.iter().filter(|change| change.after > 0) {
            store.run("INSERT OR REPLACE INTO hope_status VALUES (?,'mark',?,?,0)", params![slot, change.actor, now + RULES.mark_seconds]);
        }
    }
    store.run("INSERT OR REPLACE INTO hope_status VALUES (?,'last',0,?,?)", params![slot, now, healed]);
}

/// Inside the cast's `all`: the combo moves on, or is over after its last move.
pub fn after_step(store: &Store, slot: i64, step: &Step) {
    let stage = step.expected.as_ref().map_or(0, |state| state.stage + 1);
    if combo(step.root).is_none_or(|combo| stage >= combo.moves.len() as i64) {
        store.run("DELETE FROM hope_combo WHERE slot=?", [slot]);
        return;
    }
    let started = step.expected.as_ref().map_or(step.now, |state| state.started);
    store.run("INSERT OR REPLACE INTO hope_combo VALUES (?,?,?,?,?,?,?)", params![slot, step.root, stage, started, step.now, step.target, step.frame]);
}

/// Who a move hits: the one aimed at and nobody else, or the nearest enemy, or the nearest thing.
fn target<'a>(fight: &Fight<'a>, aim: Option<u64>, reach: f64) -> Option<&'a Actor> {
    let here = fight.at()?;
    if !fight.ready() {
        return None;
    }
    let near: Vec<&Actor> = fight.here().iter().filter(|actor| fight.alive(actor) && distance(here, actor.position) <= reach).collect();
    if let Some(key) = aim {
        return near.into_iter().find(|actor| actor.key == key);
    }
    let foes: Vec<&Actor> = near.iter().copied().filter(|actor| foe(actor)).collect();
    nearest(if foes.is_empty() { &near } else { &foes }, here)
}

/// What Hope remembers between a press and its tick. It is gone when the server stops, like a move in the air.
#[derive(Default)]
pub struct Hope {
    /// A combo button pressed early: when it counts, the combo as it was, whose game, the press.
    waiting: Option<(f64, State, u32, Activate)>,
    /// Hits still in the air: when they land, the move, on whom.
    landing: Vec<(f64, &'static Move, i64)>,
}

impl Hope {
    /// A button of the bar or of the weapon. False: neither a Hope power nor a move of a combo.
    pub fn cast(&mut self, fight: &Fight, conn: u32, request: &Activate) -> bool {
        let (store, ability) = (fight.store, request.ability);
        let state = snapshot(store, store.slot());
        let follows = RULES.combos.iter().any(|combo| combo.moves.iter().any(|follow| follow.identifier == ability));
        let Some(power) = power(ability) else {
            // The moves of a combo are played by the server only: asking for one by its number does nothing.
            if follows {
                return true;
            }
            let Some(state) = state else { return false };
            if RULES.taps.contains(&ability) || RULES.holds.contains(&ability) {
                return self.follow(fight, conn, request, state);
            }
            if RULES.ranged.contains(&ability) {
                cancel(store, &state);
            }
            return false;
        };
        if !store.learned().contains(&ability) || !fight.on_bar(ability) {
            eprintln!("combat: a Hope power the hero doesn't have on its bar");
            return true;
        }
        if fight.location.is_none() || store.vitals().current == 0 {
            if let Some(state) = state {
                cancel(store, &state);
            }
            return true;
        }
        let now = clock::now();
        if now < store.ready_at(ability) {
            return true;
        }
        let target = if power.damage != 0 { target(fight, request.aimed().then_some(request.target.0), power.reach) } else { None };
        let step = Step { expected: None, root: i64::from(ability), now, target: target.map_or(-1, |actor| actor.ordinal), frame: request.frame.0 };
        self.play(fight, power, request, step, if fight.fighting_map { power.cost } else { 0 }, Some((ability, now + power.cooldown_ms as f64 / 1000.)));
        true
    }

    /// The cast of a power or of a combo's move, with its hit now or later.
    fn play(&mut self, fight: &Fight, power: &'static Move, request: &Activate, step: Step, cost: i64, cooldown: Option<(u32, f64)>) {
        let (now, target) = (step.now, step.target);
        let hits: Vec<(i64, i64)> = if target >= 0 && power.impact == 0. { vec![(target, power.damage)] } else { Vec::new() };
        let cast = Cast { ability: power.identifier, actor: target, vector: request.vector, primary: power.caster_fx.first().cloned().unwrap_or_default().into_bytes(), secondary: Vec::new() };
        let done = fight.store.hits(&Blow { hits: &hits, everybody: &fight.everybody(), xp: fight.xp, cost, cooldown, cast: Some(cast), now, with: With::Hope(power, step) });
        if done && power.impact != 0. {
            self.landing.push((now + power.impact, power, target));
        }
    }

    /// The weapon button while a combo is open. False: the combo had run out, and the press is a plain weapon move.
    fn follow(&mut self, fight: &Fight, conn: u32, request: &Activate, state: State) -> bool {
        let (store, now) = (fight.store, clock::now());
        let Some(here) = fight.at().filter(|_| store.vitals().current != 0 && fight.ready()) else {
            cancel(store, &state);
            return true;
        };
        if !open(&state, now) {
            cancel(store, &state);
            return false;
        }
        let stage = usize::try_from(state.stage).unwrap_or(usize::MAX);
        let chain = combo(state.root);
        // The beat of the move before: of the power itself for the first move of the chain.
        let before = if stage == 0 { u32::try_from(state.root).ok().and_then(power) } else { chain.and_then(|combo| combo.moves.get(stage - 1)) };
        let Some(beat) = before.map(|before| before.beat) else {
            eprintln!("combat: the player file has a Hope combo this server doesn't know");
            return true;
        };
        if now - state.updated < beat - 1e-6 {
            self.waiting = Some((state.updated + beat, state, conn, request.clone()));
            return true;
        }
        let button = if RULES.taps.contains(&request.ability) { "tap" } else { "hold" };
        let next = chain.filter(|combo| combo.buttons.get(stage).is_some_and(|wanted| wanted == button)).and_then(|combo| combo.moves.get(stage));
        let Some(next) = next.filter(|_| now - state.updated >= RULES.least_between - 1e-9 && newer(request.frame.0, state.last_frame)) else {
            // The wrong button, too early, or the same press again.
            cancel(store, &state);
            return true;
        };
        // The enemy the combo began on, while it stands and is near; then any enemy near.
        let first = fight.here().iter().find(|actor| actor.ordinal == state.target && fight.alive(actor) && distance(here, actor.position) <= next.reach);
        let target = first.or_else(|| target(fight, None, next.reach));
        let step = Step { root: state.root, now, target: target.map_or(-1, |actor| actor.ordinal), frame: request.frame.0, expected: Some(state) };
        self.play(fight, next, request, step, 0, None);
        true
    }

    /// A hit that was in the air comes down: on whom it was aimed at, and for a move with an area on every enemy near.
    fn land(fight: &Fight, power: &Move, target: i64) {
        let Some(here) = fight.at() else { return };
        let hits: Vec<(i64, i64)> = fight.here().iter().filter(|actor| fight.alive(actor) && (actor.ordinal == target || (power.area != 0. && foe(actor) && distance(here, actor.position) <= power.area))).map(|actor| (actor.ordinal, power.damage)).collect();
        if !hits.is_empty() {
            fight.store.hits(&Blow::plain(&hits, &fight.everybody(), fight.xp, clock::now()));
        }
    }

    /// Every tick: lands the hits that are due, and plays the button that waited for its beat. `Some`: that press
    /// turned out to be a plain weapon move.
    pub fn flush(&mut self, fight: &Fight, conn: u32) -> Option<Activate> {
        let now = clock::now();
        let (due, later) = std::mem::take(&mut self.landing).into_iter().partition(|landing| landing.0 <= now);
        self.landing = later;
        for (_, power, target) in due {
            Self::land(fight, power, target);
        }
        if !self.waiting.as_ref().is_some_and(|waiting| waiting.2 == conn && clock::now() >= waiting.0) {
            return None;
        }
        let (_, state, _, request) = self.waiting.take()?;
        // The combo moved on or ended while the press waited.
        if snapshot(fight.store, fight.store.slot()).as_ref() != Some(&state) {
            return None;
        }
        (!self.follow(fight, conn, &request, state)).then_some(request)
    }
}
