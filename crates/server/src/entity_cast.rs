//! A hero's abilities as everybody around sees them: the move itself, what burns or glows on the hero while it lasts,
//! what flashes on whoever is hit. The game server writes every cast into the player file (`tutorial_cast`); the
//! area the hero is in takes them out and shows them. `baked/area-casts.json.gz` says how each ability looks.
use crate::conn::Conn;
use crate::entity::{self, pair, NOBODY};
use crate::entity_report::{Activate, Activation};
use crate::store::Store;
use crate::wire::{self, S, U};
use crate::world_push::{is_hope, tick_of};
use crate::{avatar, clock};
use serde::{Deserialize, Deserializer};
use std::collections::HashMap;

const ACTIVATE: u32 = 0x100e_0010;
/// Seconds after connecting until the Hope ring lights up: the hero has to be on screen first.
const RING_AFTER: f64 = 5.;
/// Seconds a flash on somebody who was hit stays.
const FLASH: f64 = 0.8;

fn exact<'de, D: Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    u64::deserialize(d).map(f64::from_bits)
}

/// The fields of an ability's definition that go into the announcement of a cast.
#[derive(Deserialize)]
struct Definition {
    first: String,
    second: String,
    words: [u32; 3],
    i32_40: i32,
    u32_44: u32,
    i32_48: i32,
    i32_54: i32,
    halves: [u16; 2],
    /// What flashes on whoever it hits.
    impact: Option<String>,
}

#[derive(Deserialize)]
struct Layer {
    /// Seconds into the move.
    #[serde(deserialize_with = "exact")]
    delay: f64,
    on_target: bool,
    effect: String,
}

#[derive(Deserialize)]
struct Hope {
    aura: Option<String>,
    #[serde(deserialize_with = "exact")]
    seconds: f64,
    #[serde(deserialize_with = "exact")]
    delay: f64,
    /// A move in several beats, each with its own effect.
    layers: Vec<Layer>,
    caster: Vec<String>,
    target: Vec<String>,
}

#[derive(Deserialize)]
struct Fire {
    caster: Option<String>,
    target: Option<String>,
}

fn seconds<'de, D: Deserializer<'de>>(d: D) -> Result<Option<f64>, D::Error> {
    Option::<u64>::deserialize(d).map(|bits| bits.map(f64::from_bits))
}

#[derive(Deserialize)]
struct Look {
    definition: Option<Definition>,
    hope: Option<Hope>,
    /// Seconds a Rage power's sign stays on the hero.
    #[serde(default, deserialize_with = "seconds")]
    rage: Option<f64>,
    fire: Option<Fire>,
}

#[derive(Deserialize)]
struct Looks {
    /// The ring a Hope hero wears whenever nothing else glows on it.
    ring: String,
    abilities: HashMap<u32, Look>,
}

world! {
    static LOOKS: Looks = "baked/area-casts.json.gz";
}

/// What one game is being shown of its hero's powers.
#[derive(Default)]
pub struct Shown {
    /// Flashes on those who were hit, and when each ends.
    flashes: Vec<(u64, f64)>,
    ring_at: Option<f64>,
    ring_sent: bool,
    /// When the Hope effect on the hero ends and the ring comes back.
    hope_until: Option<f64>,
    /// When the sign of a Rage power ends.
    sign_until: Option<f64>,
    aura: Option<String>,
    aura_until: f64,
    /// Beats of a Hope move still to come: (when, the command).
    beats: Vec<(f64, Vec<u8>)>,
    /// A Hope effect that starts a moment after the move: (when, the frame, who it flashes on).
    pending: Option<(f64, Vec<u8>, Vec<u64>)>,
}

/// Somebody the hero can aim at, by its number in the player file.
pub type Target<'a> = &'a dyn Fn(i64) -> Option<u64>;

fn announcement(caster: u64, ability: u32, target: u64, first: &[u8], second: &[u8], vector: [u32; 3]) -> Activate {
    let activation = Activation {
        source: pair(caster), ability, target: pair(target), bytes_14: [0; 4], u32_18: u32::MAX, integers_1c: [S(-1); 4], words_2c: [u32::MAX; 5], i32_40: S(0), u32_44: U(10),
        i32_48: S(0), u16_4c: 0, u16_4e: 0, u32_50: 0, i32_54: S(-1), first: first.to_vec(), second: second.to_vec(), vector,
    };
    Activate { activation, frame: S(0) }
}

/// A flash on somebody ends at `until`; one that is already on only lasts longer.
fn lit(flashes: &mut Vec<(u64, f64)>, key: u64, until: f64) {
    match flashes.iter_mut().find(|flash| flash.0 == key) {
        Some(flash) => flash.1 = until,
        None => flashes.push((key, until)),
    }
}

fn flash(key: u64, effect: &str, other: u64) -> Option<Vec<u8>> {
    (!effect.is_empty() && key != NOBODY).then(|| entity::effect(key, effect.as_bytes(), other))
}

pub fn frames(store: &Store, conn: &Conn, shown: &mut Shown, target_of: Target) -> Vec<Vec<u8>> {
    let (now, mut out) = (clock::now(), Vec::new());
    let casts = store.pop_casts(None);
    let hero = || avatar::key(&store.character(2));
    let ring = |out: &mut Vec<Vec<u8>>| out.push(entity::frame(&[entity::effect_on(hero(), LOOKS.ring.as_bytes())]));
    shown.flashes.retain(|&(key, until)| {
        if now >= until {
            out.push(entity::frame(&[entity::effect_off(key)]));
        }
        now < until
    });
    if now >= *shown.ring_at.get_or_insert(now + RING_AFTER) && !shown.ring_sent && shown.hope_until.is_none() && shown.sign_until.is_none() && is_hope(store) {
        // The place for such an effect keeps it until it is told to stop: always lit.
        shown.ring_sent = true;
        ring(&mut out);
    }
    if shown.hope_until.is_some_and(|until| now >= until) {
        ring(&mut out);
        (shown.hope_until, shown.aura, shown.ring_sent) = (None, None, true);
    }
    if shown.sign_until.is_some_and(|until| now >= until) {
        out.push(entity::frame(&[entity::effect_off(hero())]));
        shown.sign_until = None;
    }
    for cast in casts {
        let caster = hero();
        let aimed = target_of(cast.actor);
        if aimed.is_none() && cast.actor != -1 {
            eprintln!("a cast at somebody who is not here was not shown");
            continue;
        }
        let target = aimed.unwrap_or(NOBODY);
        let look = LOOKS.abilities.get(&cast.ability);
        let definition = look.and_then(|look| look.definition.as_ref());
        let mut activate = announcement(caster, cast.ability, target, &cast.primary, &cast.secondary, cast.vector);
        if let (Some(d), Some(choices)) = (definition, store.choices()) {
            // The game plays the move from the ability's own definition, with the hero's weapon and way of moving.
            activate = announcement(caster, cast.ability, target, d.first.as_bytes(), d.second.as_bytes(), cast.vector);
            let a = &mut activate.activation;
            (a.bytes_14, a.words_2c) = ([1, 0, 1, 0], [d.words[0], d.words[1], d.words[2], choices.weapon, choices.movement]);
            (a.i32_40, a.u32_44, a.i32_48, a.i32_54, a.u16_4c, a.u16_4e) = (S(d.i32_40), U(d.u32_44), S(d.i32_48), S(d.i32_54), d.halves[0], d.halves[1]);
            if conn.anchor.is_some() {
                activate.frame = S(tick_of(conn) as i32);
            }
        }
        let wire = wire::message(ACTIVATE, &activate);
        if let Some(hope) = look.and_then(|look| look.hope.as_ref()) {
            if !hope.layers.is_empty() {
                // A move in beats: the aura burns under all of it (sent only when it changes) and each beat goes out
                // on its own moment. A newer move drops what the one before had not shown yet.
                let mut frame = vec![wire];
                if let Some(aura) = hope.aura.as_ref().filter(|&aura| shown.aura.as_ref() != Some(aura) || now >= shown.aura_until) {
                    frame.push(entity::effect_on(caster, aura.as_bytes()));
                    (shown.aura, shown.aura_until) = (Some(aura.clone()), now + 3.);
                }
                shown.beats.clear();
                for layer in &hope.layers {
                    let beat = match (layer.on_target, aimed) {
                        (true, None) => continue,
                        (true, Some(key)) => flash(key, &layer.effect, caster),
                        (false, _) => flash(caster, &layer.effect, target),
                    };
                    let Some(beat) = beat else { continue };
                    if layer.delay != 0. {
                        shown.beats.push((now + layer.delay, beat));
                    } else {
                        frame.push(beat);
                    }
                }
                (shown.hope_until, shown.pending, shown.sign_until) = (Some(now + hope.seconds), None, None);
                out.push(entity::frame(&frame));
                continue;
            }
            shown.beats.clear();
            shown.aura = None;
            // The attack reaches its throw or kick before the construct starts. One effect can wait at a time, the
            // newest cast's, like the one place on the hero that holds it.
            let mut effects: Vec<Vec<u8>> = hope.caster.first().map(|first| entity::effect_on(caster, first.as_bytes())).into_iter().collect();
            effects.extend(hope.caster.iter().skip(1).filter_map(|effect| flash(caster, effect, target)));
            let mut flashed = Vec::new();
            if let Some(key) = aimed {
                effects.extend(hope.target.iter().map(|effect| entity::effect_on(key, effect.as_bytes())));
                if !hope.target.is_empty() {
                    flashed.push(key);
                }
            }
            let due = now + hope.delay;
            shown.hope_until = Some(due + hope.seconds);
            shown.sign_until = None;
            if hope.delay != 0. {
                shown.pending = Some((due, entity::frame(&effects), flashed));
                out.push(entity::frame(&[wire]));
            } else {
                shown.pending = None;
                flashed.iter().for_each(|&key| lit(&mut shown.flashes, key, due + FLASH));
                out.push(entity::frame(&[vec![wire], effects].concat()));
            }
            continue;
        }
        let mut effects = vec![wire];
        if let Some(lasts) = look.and_then(|look| look.rage) {
            // The sign takes the place of whatever glowed on the hero before.
            effects.push(entity::effect_on(caster, &cast.primary));
            (shown.sign_until, shown.hope_until, shown.pending) = (Some(now + lasts), None, None);
        } else if let Some(fire) = look.and_then(|look| look.fire.as_ref()) {
            effects.extend(fire.caster.as_ref().and_then(|effect| flash(caster, effect, target)));
            effects.extend(fire.target.as_ref().zip(aimed).and_then(|(effect, key)| flash(key, effect, caster)));
        } else {
            effects.push(entity::effect(caster, &cast.primary, target));
        }
        if let (Some(impact), Some(key), true) = (definition.and_then(|d| d.impact.as_ref()), aimed, look.is_some_and(|look| look.fire.is_none())) {
            effects.extend(flash(key, impact, caster));
        }
        out.push(entity::frame(&effects));
    }
    let ready: Vec<Vec<u8>> = shown.beats.iter().filter(|beat| beat.0 <= now).map(|beat| beat.1.clone()).collect();
    if !ready.is_empty() {
        out.push(entity::frame(&ready));
        shown.beats.retain(|beat| beat.0 > now);
    }
    if let Some((_, frame, flashed)) = shown.pending.take_if(|pending| now >= pending.0) {
        if shown.hope_until.is_some_and(|until| now < until) {
            out.push(frame);
            flashed.iter().for_each(|&key| lit(&mut shown.flashes, key, now + FLASH));
        }
    }
    out
}
