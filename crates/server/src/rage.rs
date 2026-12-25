//! Rage: this server's own rules for it. The names, levels and costs of its powers are the game's; what each one does,
//! for how much and how far is ours (`baked/powers.json`). Not in yet: pulling enemies in, and what the tank role adds.
//!
//! What a power leaves behind is a row in `rage_status`: on an enemy (plasma, damage over time, a taunt) or on the hero
//! (actor -1: a shield, the rage itself, a buff). Fire keeps its lasting effects in the same table.
use crate::ability::Activate;
use crate::combat::{distance, in_front, nearest, Fight};
use crate::hits::{Blow, Change, With};
use crate::powers::{Rage, SETS};
use crate::scene::Actor;
use crate::store::{Cast, Maybe, No, Store};
use crate::clock;
use rusqlite::params;

/// The package of the game all of Rage's effects are in.
const EFFECTS: &str = "DCFXPOWRAG_GENERIC_01.";
/// The hero's own lasting effects are kept under this number.
pub const HERO: i64 = -1;

fn row(ability: u32) -> Option<&'static Rage> {
    SETS.rage.powers.iter().find(|power| power.identifier == ability)
}

/// Something that lasts.
pub struct Lasting<'a> {
    pub kind: &'a str,
    /// On whom: an enemy's number, or `HERO`.
    pub actor: i64,
    pub until: f64,
    pub amount: i64,
    pub ability: u32,
    /// When it next does something by itself; 0: never.
    pub next: f64,
}

impl Lasting<'_> {
    /// A second one of the same kind on the same one takes the place of the first.
    pub fn keep(&self, store: &Store, slot: i64) {
        store.run(
            "INSERT INTO rage_status VALUES (?,?,?,?,?,?,?) ON CONFLICT(slot,kind,actor) DO UPDATE SET expires=excluded.expires, next_tick=excluded.next_tick, amount=excluded.amount, ability=excluded.ability",
            params![slot, self.kind, self.actor, self.until, self.next, self.amount, self.ability],
        );
    }
}

/// How much of a lasting effect is on somebody; 0 when there is none or it is over.
pub fn active(store: &Store, slot: i64, kind: &str, actor: i64, now: f64) -> i64 {
    store.one::<(i64,)>("SELECT amount FROM rage_status WHERE slot=? AND kind=? AND actor=? AND expires>?", params![slot, kind, actor, now]).map_or(0, |row| row.0)
}

/// Health for the hero. A hero that is down stays down.
pub fn heal(store: &Store, slot: i64, amount: i64) {
    let Some((current, maximum)) = store.one::<(i64, i64)>("SELECT current,maximum FROM vitals WHERE slot=?", [slot]) else { return };
    if current > 0 && amount > 0 {
        store.run("UPDATE vitals SET current=? WHERE slot=?", params![maximum.min(current + amount), slot]);
    }
}

/// While the hero rages, what hits it is only written down. When the rage is over it all comes at once (the crash),
/// or half of it if Violence was used in time. Inside the caller's `all`, before anything asks for the hero's health.
pub fn crash(store: &Store, slot: i64, now: f64) {
    let Some((ended, owed)) = store.one::<(f64, i64)>("SELECT expires,amount FROM rage_status WHERE slot=? AND kind='rage' AND actor=-1", [slot]).filter(|row| now >= row.0) else { return };
    if let Some((current,)) = store.one::<(i64,)>("SELECT current FROM vitals WHERE slot=?", [slot]) {
        let halved = active(store, slot, "crash_reduction", HERO, ended - 1e-6) != 0;
        store.run("UPDATE vitals SET current=? WHERE slot=?", params![(current - owed.div_euclid(if halved { 2 } else { 1 })).max(0), slot]);
    }
    store.run("DELETE FROM rage_status WHERE slot=? AND kind='rage' AND actor=-1", [slot]);
}

/// Inside the cast's `all`: what has to be true, and paid, before anybody is hit.
pub fn before_cast(store: &Store, slot: i64, power: &Rage, now: f64) -> Maybe<()> {
    crash(store, slot, now);
    // A second rage would wipe out what the first one owes: it has to wait until the first is over.
    if power.mode == "rage" && store.one::<(i64,)>("SELECT 1 FROM rage_status WHERE slot=? AND kind='rage' AND actor=-1 AND expires>?", params![slot, now]).is_some() {
        return Err(No::Cooldown);
    }
    if power.cost_type == "supercharge" {
        let current = store.one::<(i64,)>("SELECT current FROM supercharge WHERE slot=?", [slot]).map_or(0, |row| row.0);
        if current < power.cost {
            return Err(No::Power);
        }
        store.run("INSERT OR REPLACE INTO supercharge VALUES (?,?)", params![slot, current - power.cost]);
    }
    Ok(())
}

/// What a hit of this power does to this one. `health`: (now, full).
pub fn damage_for(store: &Store, slot: i64, power: &Rage, actor: i64, mut damage: i64, health: (i64, i64), now: f64) -> i64 {
    if power.plasma_bonus != 0 && active(store, slot, "plasma", actor, now) != 0 {
        damage += power.plasma_bonus;
    }
    if power.mode == "execute" && health.0 * 100 < health.1 * 35 {
        damage *= 2;
    }
    if active(store, slot, "berserk", HERO, now) != 0 && power.radius <= 7. {
        damage *= 2;
    }
    damage
}

/// Inside the cast's `all`: what the power leaves behind.
pub fn after_cast(store: &Store, slot: i64, power: &Rage, now: f64, changes: &[Change]) {
    let ability = power.identifier;
    let damage: i64 = changes.iter().map(|change| change.before - change.after).sum();
    for change in changes.iter().filter(|change| change.after > 0) {
        let actor = change.actor;
        if power.plasma {
            Lasting { kind: "plasma", actor, until: now + power.duration.max(6.), amount: 1, ability, next: 0. }.keep(store, slot);
        }
        if power.tick_damage != 0 && power.duration != 0. {
            Lasting { kind: &format!("dot:{ability}"), actor, until: now + power.duration, amount: power.tick_damage, ability, next: now + 1. }.keep(store, slot);
        }
        if power.mode == "pull" {
            Lasting { kind: "taunt", actor, until: now + 8., amount: 1, ability, next: 0. }.keep(store, slot);
        }
    }
    let mode = power.mode.as_str();
    if matches!(mode, "pull" | "heal") || power.name == "Channel Hate" {
        heal(store, slot, if damage != 0 { damage.div_euclid(2) } else if mode == "heal" { 100 } else { 0 });
    }
    if active(store, slot, "recovery", HERO, now) != 0 {
        heal(store, slot, damage.div_euclid(4));
    }
    match mode {
        "shield" => {
            let Some((maximum,)) = store.one::<(i64,)>("SELECT maximum FROM vitals WHERE slot=?", [slot]) else { return };
            Lasting { kind: "shield", actor: HERO, until: now + power.duration, amount: maximum.div_euclid(3).max(1), ability, next: 0. }.keep(store, slot);
        }
        "rage" | "recovery" | "weapon_buff" | "critical" | "berserk" => {
            Lasting { kind: mode, actor: HERO, until: now + power.duration, amount: i64::from(mode != "rage"), ability, next: 0. }.keep(store, slot);
        }
        _ => {}
    }
    if power.name == "Violence" {
        Lasting { kind: "crash_reduction", actor: HERO, until: now + 6., amount: 1, ability, next: 0. }.keep(store, slot);
    }
}

/// Damage over time that is due: one second of it on one enemy.
pub struct Tick {
    kind: String,
    pub actor: i64,
    next: f64,
    pub amount: i64,
}

impl Tick {
    /// The ability that left it, from its kind ("dot:" and the ability's number).
    pub fn ability(&self) -> u32 {
        self.kind.rsplit(':').next().filter(|digits| digits.bytes().all(|digit| digit.is_ascii_digit())).and_then(|digits| digits.parse().ok()).unwrap_or(0)
    }
}

fn due(store: &Store, now: f64) -> Vec<Tick> {
    store
        .rows::<(String, i64, f64, i64)>("SELECT kind,actor,next_tick,amount FROM rage_status WHERE slot=? AND kind LIKE 'dot:%' AND next_tick<=? AND next_tick<=expires ORDER BY next_tick", params![store.slot(), now])
        .into_iter()
        .map(|(kind, actor, next, amount)| Tick { kind, actor, next, amount })
        .collect()
}

/// Takes the tick, so nobody else hits for it again. False: somebody did already, or it is not due.
pub fn claim(store: &Store, slot: i64, tick: &Tick, now: f64) -> bool {
    let kept = store.one::<(f64, f64)>("SELECT next_tick,expires FROM rage_status WHERE slot=? AND kind=? AND actor=?", params![slot, tick.kind, tick.actor]);
    if !kept.is_some_and(|(next, until)| next == tick.next && tick.next <= until && now >= tick.next) {
        return false;
    }
    store.run("UPDATE rage_status SET next_tick=? WHERE slot=? AND kind=? AND actor=?", params![tick.next + 1., slot, tick.kind, tick.actor]);
    true
}

/// Every tick of the server: damage over time on whoever is still here, then what is over goes.
pub fn tick(fight: &Fight, now: f64) {
    let (store, everybody) = (fight.store, fight.everybody());
    for tick in due(store, now).iter().filter(|tick| everybody.contains_key(&tick.actor)) {
        store.hits(&Blow { with: With::Tick(tick), ..Blow::plain(&[(tick.actor, tick.amount)], &everybody, fight.xp, now) });
    }
    let slot = store.slot();
    let _ = store.all(|| {
        crash(store, slot, now);
        // Damage over time stays until its last second has hit, however late.
        store.run("DELETE FROM rage_status WHERE slot=? AND expires<? AND (next_tick=0 OR next_tick>expires)", params![slot, now]);
        Ok(())
    });
}

/// A button of the bar. False: not a Rage power.
pub fn cast(fight: &Fight, request: &Activate) -> bool {
    let Some(power) = row(request.ability) else { return false };
    let (store, ability) = (fight.store, power.identifier);
    if !store.learned().contains(&ability) || !fight.on_bar(ability) {
        eprintln!("combat: a Rage power the hero doesn't have on its bar");
        return true;
    }
    let Some(here) = fight.place() else { return true };
    let now = clock::now();
    if store.vitals().current == 0 || now < store.ready_at(ability) {
        return true;
    }
    let far = |actor: &&Actor| distance(here, actor.position);
    let mut targets: Vec<&Actor> = if power.damage != 0 && fight.ready() { fight.living().into_iter().filter(|actor| far(actor) <= power.radius).collect() } else { Vec::new() };
    match power.mode.as_str() {
        // Aiming at somebody who can't be hit never turns the hit on somebody else.
        "single" | "execute" if request.aimed() => targets = targets.into_iter().filter(|actor| actor.key == request.target.0).take(1).collect(),
        "single" | "execute" => targets = nearest(&targets, here).into_iter().collect(),
        "cone" => targets.retain(|actor| far(actor) < 0.01 || in_front(here, fight.facing(), actor.position)),
        _ => {}
    }
    let hits: Vec<(i64, i64)> = targets.iter().map(|actor| (actor.ordinal, power.damage)).collect();
    let cast = Cast { ability, actor: targets.first().map_or(-1, |actor| actor.ordinal), vector: request.vector, primary: [EFFECTS, &power.asset].concat().into_bytes(), secondary: Vec::new() };
    store.hits(&Blow {
        hits: &hits,
        everybody: &fight.everybody(),
        xp: fight.xp,
        cost: if power.cost_type == "power" { power.cost } else { 0 },
        cooldown: Some((ability, now + power.cooldown_ms as f64 / 1000.)),
        cast: Some(cast),
        now,
        with: With::Rage(power),
    });
    true
}
