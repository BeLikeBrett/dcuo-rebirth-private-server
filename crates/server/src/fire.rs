//! Fire: who a cast reaches, for how much, and what stays behind: burning enemies, damage and healing over time, a
//! shield, wards, a hotter weapon. Every number is in `fire-numbers.json`, which says of each whether it was measured or
//! estimated. A hit is a share of the hero's Might, a heal or shield a share of its full health.
//! Not in: knocking down, pulling, holding, taunts and what the tank role adds.
//!
//! Damage over time (`dot:`), healing over time (`hot:`), the shield and the buffs are rows of Rage's `rage_status`,
//! which ticks and ends them already.
use crate::ability::Activate;
use crate::combat::{distance, in_front, nearest, Fight};
use crate::hits::{Blow, With};
use crate::rage::{self, Lasting, HERO};
use crate::scene::Actor;
use crate::store::{Cast, Maybe, No, Store};
use crate::{clock, numbers};
use rusqlite::params;
use serde::Deserialize;

#[derive(Deserialize)]
struct Effects {
    caster: String,
    target: String,
}

/// One ability. What it doesn't do is 0.
#[derive(Deserialize)]
pub struct Row {
    id: u32,
    cost: i64,
    /// Supercharge it costs.
    supercharge: i64,
    cooldown_ms: i64,
    range: f64,
    /// `self`, `self_area`, `cone`, `target` or `target_area`.
    shape: String,
    max_targets: usize,
    effects: Effects,
    #[serde(default)]
    radius: f64,
    #[serde(default)]
    hit: f64,
    /// How much more hits and ticks do to somebody who burns.
    #[serde(default)]
    burning_bonus: f64,
    #[serde(default)]
    tick: f64,
    #[serde(default)]
    ticks: f64,
    /// Sets on fire.
    #[serde(default)]
    burns: i64,
    /// Times as much on somebody with little health left.
    #[serde(default)]
    execute: i64,
    #[serde(default)]
    heal: f64,
    /// More healing when somebody it reached burns.
    #[serde(default)]
    heal_burning: f64,
    #[serde(default)]
    heal_tick: f64,
    #[serde(default)]
    heal_ticks: f64,
    /// How long shield, wards and buffs hold.
    #[serde(default)]
    seconds: f64,
    #[serde(default)]
    shield: f64,
    /// What whoever hits the hero burns for.
    #[serde(default)]
    attacker_tick: f64,
    #[serde(default)]
    ward_heal: f64,
    #[serde(default)]
    ward_hits: i64,
    #[serde(default)]
    weapon_bonus: f64,
    /// Supercharge a hit with it builds, when that is not the usual amount.
    #[serde(default)]
    pub supercharge_gain: i64,
}

#[derive(Deserialize)]
struct Number {
    value: f64,
}

#[derive(Deserialize)]
struct File {
    burning_seconds: Number,
    abilities: Vec<Row>,
}

world! {
    static FIRE: File = "fire-numbers.json";
}

pub fn row(ability: u32) -> Option<&'static Row> {
    FIRE.abilities.iter().find(|row| row.id == ability)
}

fn burning(store: &Store, slot: i64, actor: i64, now: f64) -> bool {
    store.one::<(i64,)>("SELECT 1 FROM tutorial_burning WHERE slot=? AND actor=? AND expires>?", params![slot, actor, now]).is_some()
}

fn ignite(store: &Store, slot: i64, actor: i64, now: f64) {
    let until = now + FIRE.burning_seconds.value;
    store.run("INSERT OR REPLACE INTO tutorial_burning VALUES (?,?,?,?)", params![slot, actor, until, until + 1.]);
}

/// Inside the cast's `all`: a supercharge power takes its supercharge.
pub fn before_cast(store: &Store, slot: i64, power: &Row) -> Maybe<()> {
    if power.supercharge != 0 {
        let current = store.supercharge().0;
        if current < power.supercharge {
            return Err(No::Power);
        }
        store.run("INSERT OR REPLACE INTO supercharge VALUES (?,?)", params![slot, current - power.supercharge]);
    }
    Ok(())
}

/// What a hit of this power does to this one. `health`: (now, full).
pub fn damage_for(store: &Store, slot: i64, power: &Row, actor: i64, mut damage: i64, health: (i64, i64), now: f64) -> i64 {
    if power.burning_bonus != 0. && burning(store, slot, actor, now) {
        damage += numbers::round(damage as f64 * power.burning_bonus);
    }
    if power.execute != 0 && health.0 * 100 < health.1 * 35 {
        damage *= power.execute;
    }
    damage
}

/// Inside the cast's `all`: what the power leaves behind. `reached`: who it got to and is still up.
pub fn after_cast(store: &Store, slot: i64, power: &Row, now: f64, reached: &[i64], might: i64, share: f64) {
    let ability = power.id;
    let health = store.one::<(i64,)>("SELECT maximum FROM vitals WHERE slot=?", [slot]).map_or(0, |row| row.0) as f64;
    let burned = reached.iter().any(|actor| burning(store, slot, *actor, now));
    for &actor in reached {
        if power.tick != 0. {
            let mut amount = numbers::round(power.tick * might as f64 * share).max(1);
            if power.burning_bonus != 0. && burning(store, slot, actor, now) {
                amount += numbers::round(amount as f64 * power.burning_bonus);
            }
            Lasting { kind: &format!("dot:{ability}"), actor, until: now + power.ticks, amount, ability, next: now + 1. }.keep(store, slot);
        }
        if power.burns != 0 {
            ignite(store, slot, actor, now);
        }
    }
    rage::heal(store, slot, numbers::round((power.heal + if burned { power.heal_burning } else { 0. }) * health));
    if power.heal_tick != 0. {
        Lasting { kind: &format!("hot:{ability}"), actor: HERO, until: now + power.heal_ticks, amount: numbers::round(power.heal_tick * health), ability, next: now + 1. }.keep(store, slot);
    }
    let until = now + power.seconds;
    if power.shield != 0. {
        Lasting { kind: "shield", actor: HERO, until, amount: numbers::round(power.shield * health), ability, next: 0. }.keep(store, slot);
    }
    if power.attacker_tick != 0. {
        Lasting { kind: "immolation", actor: HERO, until, amount: numbers::round(power.attacker_tick * might as f64).max(1), ability, next: 0. }.keep(store, slot);
    }
    if power.ward_hits != 0 {
        store.run("INSERT OR REPLACE INTO fire_ward VALUES (?,?,?,?)", params![slot, until, numbers::round(power.ward_heal * health), power.ward_hits]);
    }
    if power.weapon_bonus != 0. {
        Lasting { kind: "fiery_weapon", actor: HERO, until, amount: numbers::round(power.weapon_bonus * 100.), ability, next: 0. }.keep(store, slot);
    }
}

/// What a weapon hit does while Fiery Weapon holds.
pub fn weapon_damage(store: &Store, damage: i64, now: f64) -> i64 {
    let percent = rage::active(store, store.slot(), "fiery_weapon", HERO, now);
    damage + numbers::round((damage * percent) as f64 / 100.)
}

/// Healing over time. Each second of it is paid once, whoever looks first.
pub fn heals(store: &Store, now: f64) {
    let slot = store.slot();
    let due = || store.rows::<(String, f64, i64)>("SELECT kind,next_tick,amount FROM rage_status WHERE slot=? AND kind LIKE 'hot:%' AND next_tick<=? AND next_tick<=expires", params![slot, now]);
    if due().is_empty() {
        return;
    }
    let _ = store.all(|| {
        for (kind, tick, amount) in due() {
            store.run("UPDATE rage_status SET next_tick=? WHERE slot=? AND kind=? AND actor=-1", params![tick + 1., slot, kind]);
            rage::heal(store, slot, amount);
        }
        Ok(())
    });
}

/// Who a cast reaches, the one it is aimed at first.
fn reached<'a>(power: &Row, here: [f64; 3], facing: [f64; 3], chosen: u64, living: &[&'a Actor]) -> Vec<&'a Actor> {
    let shape = power.shape.as_str();
    if shape == "self" {
        return Vec::new();
    }
    let mut centre = here;
    if matches!(shape, "target" | "target_area") {
        let near: Vec<&Actor> = living.iter().copied().filter(|actor| distance(here, actor.position) <= power.range).collect();
        let Some(main) = near.iter().copied().find(|actor| actor.key == chosen).or_else(|| nearest(&near, here)) else { return Vec::new() };
        if shape == "target" {
            return vec![main];
        }
        centre = main.position;
    }
    let mut reached: Vec<&Actor> = living.iter().copied().filter(|actor| distance(centre, actor.position) <= power.radius && (shape != "cone" || in_front(here, facing, actor.position))).collect();
    reached.sort_by(|a, b| distance(centre, a.position).total_cmp(&distance(centre, b.position)));
    reached.truncate(power.max_targets);
    reached
}

/// A button of the bar. False: not a Fire ability.
pub fn cast(fight: &Fight, request: &Activate) -> bool {
    let Some(power) = row(request.ability) else { return false };
    let (store, ability) = (fight.store, power.id);
    if !fight.on_bar(ability) || !fight.ready() {
        return true;
    }
    let Some(here) = fight.place() else { return true };
    let targets = reached(power, here, fight.facing(), request.target.0, &fight.living());
    if targets.is_empty() && matches!(power.shape.as_str(), "target" | "target_area") {
        return true;
    }
    let might = numbers::might(store.character(2).level.0);
    let share = numbers::share(targets.len());
    let damage = if power.hit != 0. { numbers::round(power.hit * might as f64 * share).max(1) } else { 0 };
    let now = clock::now();
    let ordinals: Vec<i64> = targets.iter().map(|actor| actor.ordinal).collect();
    let hits: Vec<(i64, i64)> = ordinals.iter().filter(|_| damage != 0).map(|actor| (*actor, damage)).collect();
    let effect = if power.effects.caster.is_empty() { &power.effects.target } else { &power.effects.caster };
    store.hits(&Blow {
        hits: &hits,
        everybody: &fight.everybody(),
        xp: fight.xp,
        cost: power.cost,
        cooldown: Some((ability, now + power.cooldown_ms as f64 / 1000.)),
        cast: Some(Cast { ability, actor: ordinals.first().copied().unwrap_or(-1), vector: request.vector, primary: effect.clone().into_bytes(), secondary: Vec::new() }),
        now,
        with: With::Fire { power, reached: &ordinals, might, share },
    });
    true
}
