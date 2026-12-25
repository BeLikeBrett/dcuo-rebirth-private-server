//! Hits as the game is told about them. The floating numbers, criticals and lines of the combat log come from these
//! reports; a health bar alone changes silently. A report says who hit whom, by how much, with what, where and when.
//! Everything else in it is kept from a recorded report of the same sort (`combat-templates.json`,
//! `npc-attacks.json`, `city-fights.json`).
use crate::codec::Read;
use crate::entity::pair;
use crate::wire::{self, Key, Text, Wire, S, U};
use crate::{clock, data};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::LazyLock;

pub const REPORT: u32 = 0x1003_0009;
const ACTIVATE: u32 = 0x100e_0010;
pub const HIT: i64 = 5;
const CRITICAL: i64 = 6;
/// What a guard of Brainiac's ship did to a hero of level 1 to 3: 2 to 4, mostly 4.
const SENTRY_DAMAGE: [i64; 5] = [2, 3, 4, 4, 4];

wire! {
    pub struct Blow {
        source: (S, S),
        split64_08: Key,
        u32_10: u32,
        u8_14: u8,
        i32_18: S,
        i32_1c: S,
        raw_20: Text,
        raw_3c: Text,
        raw_58: Text,
        ability: u32,
        u32_78: u32,
        at: [u32; 3],
        halves_90: [u16; 3],
        /// 5 a hit, 6 a critical one; the recorded power reports carry 7.
        result: S,
        u8_a4: u8,
    }

    pub struct Report {
        target: (S, S),
        /// Damage is negative.
        change: S,
        u8_a8: u8,
        /// 1 damage, 4 healing.
        sort: u8,
        blow: Blow,
        /// The area's clock.
        frame: S,
    }

    /// Somebody starts an ability, for everybody to see.
    pub struct Activation {
        source: (S, S),
        ability: u32,
        target: (S, S),
        bytes_14: [u8; 4],
        u32_18: u32,
        integers_1c: [S; 4],
        words_2c: [u32; 5],
        i32_40: S,
        u32_44: U,
        i32_48: S,
        u16_4c: u16,
        u16_4e: u16,
        u32_50: u32,
        i32_54: S,
        first: Text,
        second: Text,
        vector: [u32; 3],
    }

    pub struct Activate { activation: Activation, frame: S }
}

/// A recorded message from its hex digits. What follows it in the recording is left alone.
fn recorded<T: Wire>(kind: u32, hex: &str) -> Option<T> {
    let bytes = data::hex(hex);
    T::take(&mut Read::new(bytes.strip_prefix(&kind.to_be_bytes())?))
}

#[derive(Deserialize)]
struct Template {
    wire: String,
}

#[derive(Deserialize)]
struct AttackFile {
    #[serde(default)]
    activation: Option<String>,
    report: String,
    /// Every amount it was seen to do: one of them is drawn.
    damage: Vec<i64>,
}

#[derive(Deserialize)]
struct Fights {
    attacks: Vec<AttackFile>,
}

struct Attack {
    activation: Option<Activate>,
    report: Report,
    damage: Vec<i64>,
}

static TEMPLATES: LazyLock<HashMap<String, Report>> = LazyLock::new(|| {
    data::json::<HashMap<String, Template>>("combat-templates.json").into_iter().filter_map(|(name, template)| Some((name, recorded(REPORT, &template.wire)?))).collect()
});

/// What each sort of enemy does: by its kind for the people of the city, by its health for everybody else.
static ATTACKS: LazyLock<HashMap<String, Vec<Attack>>> = LazyLock::new(|| {
    let read = |rows: Vec<AttackFile>| -> Vec<Attack> {
        // An attack that never did anything can't be drawn.
        rows.into_iter().filter(|row| !row.damage.is_empty()).filter_map(|row| Some(Attack { activation: row.activation.filter(|hex| !hex.is_empty()).and_then(|hex| recorded(ACTIVATE, &hex)), report: recorded(REPORT, &row.report)?, damage: row.damage })).collect()
    };
    let mut out: HashMap<String, Vec<Attack>> = data::json::<HashMap<String, Vec<AttackFile>>>("npc-attacks.json").into_iter().map(|(health, rows)| (health, read(rows))).collect();
    out.extend(data::json::<HashMap<String, Fights>>("city-fights.json").into_iter().map(|(kind, fights)| (format!("kind {kind}"), read(fights.attacks))));
    out
});

fn floats(at: [f64; 3]) -> [u32; 3] {
    at.map(|v| (v as f32).to_bits())
}

fn filled(mut report: Report, source: u64, target: u64, damage: i64, frame: i64, at: [f64; 3]) -> Report {
    (report.blow.source, report.blow.at) = (pair(source), floats(at));
    (report.target, report.change, report.sort, report.frame) = (pair(target), S(-damage as i32), 1, S(frame as i32));
    report
}

/// A hit of the hero's, with a weapon (`ability` 0) or with a power.
pub fn hit(hero: u64, target: u64, damage: i64, result: i64, frame: i64, at: [f64; 3], ability: u32) -> Option<Vec<u8>> {
    let power = ability != 0;
    let mut report = filled(TEMPLATES.get(if power { "player_power" } else { "player_melee" })?.clone(), hero, target, damage, frame, at);
    // A power's own report says 7 where a weapon's says 5.
    if result == CRITICAL || !power {
        report.blow.result = S(result as i32);
    }
    if power {
        report.blow.ability = ability;
    }
    Some(wire::message(REPORT, &report))
}

/// What an enemy does to the hero now: the move everybody sees (if it has one), the report, and the damage. The attack
/// is drawn by how often that sort of enemy used it on the recorded player, the damage from what that attack did.
pub fn attack(kind: Option<u32>, maximum: i64, source: u64, target: u64, frame: i64, at: [f64; 3]) -> (Option<Vec<u8>>, Report, i64) {
    let rows = kind.and_then(|kind| ATTACKS.get(&format!("kind {kind}"))).filter(|rows| !rows.is_empty()).or_else(|| ATTACKS.get(&maximum.to_string())).filter(|rows| !rows.is_empty());
    let Some(rows) = rows else {
        let damage = *clock::pick(&SENTRY_DAMAGE);
        let sentry = TEMPLATES.get("npc_sentry").expect("The download is incomplete: combat-templates.json has no npc_sentry.");
        let mut report = filled(sentry.clone(), source, target, damage, frame, at);
        report.blow.result = S(HIT as i32);
        return (None, report, damage);
    };
    let mut share = clock::roll() * rows.iter().map(|row| row.damage.len() as f64).sum::<f64>();
    let row = rows.iter().find(|row| {
        share -= row.damage.len() as f64;
        share < 0.
    }).unwrap_or(&rows[rows.len() - 1]);
    let damage = *clock::pick(&row.damage);
    let activation = row.activation.clone().map(|mut activate| {
        activate.activation.source = pair(source);
        if activate.activation.target != (S(-1), S(-1)) {
            activate.activation.target = pair(target);
        }
        wire::message(ACTIVATE, &activate)
    });
    let mut report = filled(row.report.clone(), source, target, damage, frame, at);
    report.blow.result = S(HIT as i32);
    (activation, report, damage)
}

/// The report with what the hit really took off.
pub fn applied(mut report: Report, damage: i64) -> Vec<u8> {
    report.change = S(-damage as i32);
    wire::message(REPORT, &report)
}
