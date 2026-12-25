//! What the game is told about its own hero when something about it changed: health, power, supercharge, experience
//! and level, what it knows and what is on its bar. The rules change the player file; here it is compared with what
//! the game was last told, once a tick.
use crate::codec::Write;
use crate::conn::Conn;
use crate::powers::Power;
use crate::store::Store;
use crate::{avatar, clock};
use std::collections::HashMap;

const LEARNED: u32 = 0x100e_00f5;

world! {
    /// "You learned ...": for each power set its number and (name, icon) of its abilities, in the order the sets are asked.
    static NOTICES: Vec<(u32, HashMap<String, (String, String)>)> = "baked/learned.json";
}

/// What the game was told when the hero came into sight.
pub fn sent(store: &Store, conn: &mut Conn) {
    let (health, power) = (store.vitals(), store.power());
    conn.health_sent = Some((health.current, health.maximum));
    conn.power_sent = Some((power.current, power.maximum));
    conn.supercharge_sent = Some(store.supercharge());
    conn.xp_sent = Some(store.rewards().xp);
    conn.known_sent = Some(store.learned());
    conn.tray_sent = Some(store.tray());
}

/// Health, supercharge, experience and level.
pub fn vitals(store: &Store, conn: &mut Conn) -> Vec<Vec<u8>> {
    let (key, mut out) = (avatar::key(&store.character(2)), Vec::new());
    let health = store.vitals();
    if conn.health_sent.is_some_and(|sent| sent != (health.current, health.maximum)) {
        out.push(avatar::change(key, 8, avatar::health(health)));
    }
    conn.health_sent = Some((health.current, health.maximum));
    let supercharge = store.supercharge();
    if conn.supercharge_sent.is_some_and(|sent| sent != supercharge) {
        out.push(avatar::change(key, 8, avatar::supercharge(supercharge.0, supercharge.1)));
    }
    conn.supercharge_sent = Some(supercharge);
    let xp = store.rewards().xp;
    if conn.xp_sent.is_some_and(|sent| sent != xp) {
        out.push(avatar::change(key, 24, avatar::experience(xp)));
        out.push(avatar::change(key, 46, avatar::level(store.character(2).level.0)));
        conn.xp_sent = Some(xp);
        eprintln!("    experience now {xp}");
    }
    out
}

/// Power as it comes back, and what the hero learned or put on its bar.
pub fn powers(store: &Store, conn: &mut Conn) -> Vec<Vec<u8>> {
    let (key, mut out) = (avatar::key(&store.character(2)), Vec::new());
    let power = store.regenerate_power(clock::now());
    if conn.power_sent.is_some_and(|sent| sent != (power.current, power.maximum)) {
        out.push(avatar::change(key, 8, avatar::power(power)));
        conn.power_sent = Some((power.current, power.maximum));
    }
    let (learned, tray) = (store.learned(), store.tray());
    if let Some(before) = conn.known_sent.clone().filter(|before| *before != learned || conn.tray_sent.as_ref().is_some_and(|sent| *sent != tray)) {
        let known = avatar::known(&learned);
        out.push(avatar::change(key, 9, avatar::knows(known.iter().copied().chain(tray.iter().map(|slot| slot.1)))));
        out.push(avatar::change(key, 32, avatar::loadout(&tray, &known)));
        let record = store.character(2);
        if Power::named(record.power_name()) == Power::Rage {
            out.push(avatar::change(key, 28, avatar::traits(store.skill_points(), &avatar::rage_traits(&learned))));
        }
        let new: Vec<u32> = learned.iter().copied().filter(|ability| !before.contains(ability)).collect();
        conn.known_sent = Some(learned);
        out.extend(notice(&new));
    }
    conn.tray_sent = Some(tray);
    out
}

/// "You learned ...", from the first power set that knows one of these abilities.
fn notice(new: &[u32]) -> Option<Vec<u8>> {
    NOTICES.iter().find_map(|(power, abilities)| {
        let entries: Vec<&(String, String)> = new.iter().filter_map(|ability| abilities.get(&ability.to_string())).collect();
        if entries.is_empty() {
            return None;
        }
        let mut out = LEARNED.to_be_bytes().to_vec();
        out.unsigned(entries.len() as u32);
        for (name, icon) in entries {
            out.raw(&[0, 0]).signed(0x16).text(name.as_bytes()).raw(&[0]).text(icon.as_bytes());
        }
        out.extend_from_slice(&power.to_be_bytes());
        Some(out)
    })
}

