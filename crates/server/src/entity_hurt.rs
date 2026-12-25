//! An enemy has hit the hero: what that does to the hero, and what the hero's powers do back. A shield takes it
//! first; while a Rage power holds, the damage is only written down and comes all at once when the rage ends.
use crate::powers::SETS;
use crate::store::{Maybe, Pool, Store};
use crate::world_script::Person;
use crate::{clock, numbers};
use rusqlite::params;
use serde::Deserialize;

const IMMOLATION: u32 = 713454;
/// What Reflection gives back for every hit, and what beating somebody with it is worth. The ship's and the city's own
/// reward per enemy is the game server's business; the area's server never learned it and uses the first tutorial's.
const REFLECTED: i64 = 49;
const REFLECTED_DEFEAT_XP: i64 = 250;
const CRITICAL: i64 = 6;

#[derive(Deserialize)]
struct Number {
    value: f64,
}

#[derive(Deserialize)]
struct FireAbility {
    id: u32,
    #[serde(default)]
    ticks: f64,
}

#[derive(Deserialize)]
struct Fire {
    burning_seconds: Number,
    abilities: Vec<FireAbility>,
}

world! {
    static FIRE: Fire = "fire-numbers.json";
}

/// What a hit did.
pub struct Hit {
    pub applied: i64,
}

/// How much of a lasting effect is left on somebody (-1: the hero), 0 when it is over.
fn active(store: &Store, slot: i64, kind: &str, actor: i64, now: f64) -> i64 {
    store.one::<(i64,)>("SELECT amount FROM rage_status WHERE slot=? AND kind=? AND actor=? AND expires>?", params![slot, kind, actor, now]).map_or(0, |row| row.0)
}

/// A rage that is over costs what it kept away, or half of that.
fn expire_rage(store: &Store, slot: i64, now: f64) {
    let Some((expires, amount)) = store.one::<(f64, i64)>("SELECT expires,amount FROM rage_status WHERE slot=? AND kind='rage' AND actor=-1", [slot]).filter(|row| now >= row.0) else { return };
    let current = store.vitals().current;
    let halved = active(store, slot, "crash_reduction", -1, expires - 1e-6) != 0;
    store.run("UPDATE vitals SET current=? WHERE slot=?", params![(current - amount.div_euclid(if halved { 2 } else { 1 })).max(0), slot]);
    store.run("DELETE FROM rage_status WHERE slot=? AND kind='rage' AND actor=-1", [slot]);
}

fn heal(store: &Store, slot: i64, amount: i64) {
    let Some((current, maximum)) = store.one::<(i64, i64)>("SELECT current,maximum FROM vitals WHERE slot=?", [slot]) else { return };
    if current > 0 && amount > 0 {
        store.run("UPDATE vitals SET current=? WHERE slot=?", params![maximum.min(current + amount), slot]);
    }
}

/// The hero takes `amount`.
pub fn receive(store: &Store, amount: i64, now: f64) -> Hit {
    let slot = store.slot();
    let done: Maybe<Hit> = store.all(|| {
        expire_rage(store, slot, now);
        let Pool { current, maximum } = store.vitals();
        let shield = if current > 0 { active(store, slot, "shield", -1, now) } else { 0 };
        let absorbed = amount.min(shield);
        if absorbed != 0 {
            store.run("UPDATE rage_status SET amount=amount-? WHERE slot=? AND kind='shield' AND actor=-1", params![absorbed, slot]);
        }
        let remaining = amount - absorbed;
        let rage = store.one::<(u32,)>("SELECT ability FROM rage_status WHERE slot=? AND kind='rage' AND actor=-1 AND expires>?", params![slot, now]);
        match rage.filter(|_| current > 0) {
            Some((ability,)) => {
                // Vindictive is the one rage that costs nothing afterwards.
                if SETS.rage.powers.iter().all(|power| power.name != "Vindictive" || power.identifier != ability) {
                    store.run("UPDATE rage_status SET amount=amount+? WHERE slot=? AND kind='rage' AND actor=-1", params![remaining, slot]);
                }
                Ok(Hit { applied: 0 })
            }
            None => {
                let applied = remaining.min(current.max(0));
                store.run("INSERT OR REPLACE INTO vitals VALUES (?,?,?)", params![slot, current - applied, maximum]);
                store.note_hurt(slot, now);
                Ok(Hit { applied })
            }
        }
    });
    done.unwrap_or(Hit { applied: 0 })
}

/// Fire: whoever hits a burning hero burns (Immolation), and a ward heals the hero for some hits.
pub fn struck(store: &Store, enemy: &Person, now: f64) {
    let slot = store.slot();
    let _ = store.all(|| {
        let amount = active(store, slot, "immolation", -1, now);
        if amount != 0 && store.actor_health(enemy.ordinal, enemy.maximum).current > 0 {
            let ticks = FIRE.abilities.iter().find(|ability| ability.id == IMMOLATION).map_or(0., |ability| ability.ticks);
            store.run(
                "INSERT INTO rage_status VALUES (?,?,?,?,?,?,?) ON CONFLICT(slot,kind,actor) DO UPDATE SET expires=excluded.expires, next_tick=excluded.next_tick, amount=excluded.amount, ability=excluded.ability",
                params![slot, format!("dot:{IMMOLATION}"), enemy.ordinal, now + ticks, now + 1., amount, IMMOLATION],
            );
            let until = now + FIRE.burning_seconds.value;
            store.run("INSERT OR REPLACE INTO tutorial_burning VALUES (?,?,?,?)", params![slot, enemy.ordinal, until, until + 1.]);
        }
        if let Some((healing,)) = store.one::<(i64,)>("SELECT heal FROM fire_ward WHERE slot=? AND until>? AND hits>0", params![slot, now]) {
            heal(store, slot, healing);
            store.run("UPDATE fire_ward SET hits=hits-1 WHERE slot=?", [slot]);
        }
        Ok(())
    });
}

/// Ice: while Reflection is up, whoever hits the hero gets some of it back. True when it did.
pub fn reflect(store: &Store, enemy: &Person, now: f64) -> bool {
    let slot = store.slot();
    let up = store.one::<(f64,)>("SELECT until FROM ice_reflection WHERE slot=?", [slot]).is_some_and(|row| now < row.0);
    let before = store.actor_health(enemy.ordinal, enemy.maximum);
    if !up || before.current <= 0 || before.maximum != enemy.maximum {
        return false;
    }
    let _ = store.all(|| {
        // Every hit is a little more or less than its number, and now and then a critical one.
        let spread = numbers::combat("spread");
        let rolled = REFLECTED as f64 * clock::between(1. - spread, 1. + spread);
        let (damage, result) = if clock::roll() < numbers::combat("crit_chance") { (numbers::round(rolled * numbers::combat("crit_multiplier")).max(1), CRITICAL) } else { (numbers::round(rolled).max(1), 5) };
        let after = (before.current - damage).max(0);
        store.run("INSERT INTO combat_event(slot,created,actor,damage,result,ability) VALUES (?,?,?,?,?,0)", params![slot, clock::now(), enemy.ordinal, before.current - after, result]);
        store.run("INSERT OR REPLACE INTO tutorial_actor VALUES (?,?,?,?)", params![slot, enemy.ordinal, after, enemy.maximum]);
        if after == 0 {
            store.credit_xp(slot, REFLECTED_DEFEAT_XP)?;
            store.run("INSERT INTO tutorial_reward(slot,xp,combat_complete) VALUES (?,0,1) ON CONFLICT(slot) DO UPDATE SET combat_complete=1", [slot]);
        }
        Ok(())
    });
    true
}
