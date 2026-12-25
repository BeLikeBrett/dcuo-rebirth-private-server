//! `definitions.bin.gz`: what the game can look up about abilities, effects and traits. The rows read out of the
//! recordings plus the ones made for this server's own powers, each as the bytes the game takes; then the lists of
//! numbers that decide which lookups the server answers itself, and which recorded answers its own replace.
use crate::bake::{Bake, FIRST, GAME};
use crate::rows::{Answer, Named, Rows, ABILITIES, MOVEMENTS, PAGES, POWERS, TRAITS};
use crate::sets::Sets;
use server::character::Label;
use server::codec::Write;

/// The city's recording has far more rows than the ship's: there the game looked up what a hero meets later.
const LIBRARY: &str = "city.dcuorec.gz";
const LIBRARY_GAME: &str = "64.37.172.79:15336";
const ANSWER: [u8; 4] = [0x10, 0x63, 0x00, 0x01];
/// Names the game asks for that no recording may hold: the ways to move, and powers.
const MOVEMENT_NAMES: [(u32, &[u8]); 3] = [(0x2719e2, b"Flight"), (0x2719e8, b"Super Speed"), (0x2719eb, b"Skimming")];
const POWER_NAMES: [(u32, &[u8]); 6] = [(0x915, b"Electricity"), (0xa6b, b"Light"), (0x1af6, b"Atomic"), (0x1b6b, b"Mental"), (0x1ba017, b"Quantum"), (0x1e670e, b"Rage")];
/// Two numbers the game asks for together with what every new hero knows.
const WITH_THE_BASICS: [u32; 2] = [102_902, 5_028_449];

/// A short fingerprint of some bytes (FNV-1a, 64 bits), the same one the server takes of a recorded answer.
fn fingerprint(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325, |value, byte| (value ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3))
}

fn sorted(numbers: impl IntoIterator<Item = u32>) -> Vec<u32> {
    let mut numbers: Vec<u32> = numbers.into_iter().collect();
    numbers.sort_unstable();
    numbers.dedup();
    numbers
}

/// Every row the recordings hold, then ours.
fn rows(bake: &Bake, sets: &Sets) -> Result<Rows, String> {
    let mut rows = Rows::default();
    let mut recorded = bake.connection(FIRST, GAME)?;
    if bake.world.join(LIBRARY).exists() {
        recorded.extend(bake.connection(LIBRARY, LIBRARY_GAME)?);
    }
    for (_, answer) in recorded.iter().filter(|(from_game, message)| !from_game && message.starts_with(&ANSWER)) {
        // An answer with something in it that can't be read is left out whole: half of it could be wrong.
        if let Some(answer) = Answer::read(answer) {
            rows.add_answer(&answer);
        }
    }
    for (list, names) in [(MOVEMENTS, &MOVEMENT_NAMES[..]), (POWERS, &POWER_NAMES[..])] {
        for &(identifier, name) in names {
            if !rows.has(list, identifier) {
                rows.add(list, identifier, &Named { identifier, name: Label::new(name) })?;
            }
        }
    }
    sets.rage.rows().iter().try_for_each(|row| rows.add(ABILITIES, row.identifier, row))?;
    sets.rage.traits().iter().try_for_each(|row| rows.add(TRAITS, row.identifier, row))?;
    rows.add(PAGES, sets.rage.page().identifier, &sets.rage.page())?;
    sets.hope.rows()?.iter().try_for_each(|row| rows.add(ABILITIES, row.identifier, row))?;
    sets.fire_rows.iter().chain(&sets.ice_rows).try_for_each(|row| rows.add(ABILITIES, row.identifier, row))?;
    Ok(rows)
}

pub fn bake(bake: &Bake) -> Result<(), String> {
    let sets = Sets::read(bake)?;
    let rows = rows(bake, &sets)?;
    let base = sorted(server::avatar::STARTER_KNOWN.into_iter().chain(WITH_THE_BASICS));
    let ours = sorted(sets.numbers());
    // The recordings were made with a Fire hero. An answer that is only about what that hero knew at the start is
    // the one the server writes itself for every power, so the recorded one must not be played as well.
    let profile = sorted(base.iter().copied().chain(server::powers::FIRE_STARTER));
    let mut replaced = Vec::new();
    for scope in crate::zones::recorded(bake)? {
        for answer in scope.iter().flat_map(|(_, times)| times).flat_map(|(_, answers)| answers).filter(|answer| answer.starts_with(&ANSWER)) {
            let abilities = Answer::read(answer).map(|answer| answer.abilities).unwrap_or_default();
            if !abilities.is_empty() && abilities.iter().all(|row| profile.binary_search(&row.identifier).is_ok()) {
                replaced.push(fingerprint(answer.get(12..).unwrap_or(&[])));
            }
        }
    }
    replaced.sort_unstable();
    replaced.dedup();
    let mut out = (rows.len() as u32).to_be_bytes().to_vec();
    for (list, identifier, row) in rows.in_order() {
        out.raw(&[*list]).raw(&identifier.to_be_bytes()).blob(row);
    }
    for numbers in [&base, &ours] {
        out.raw(&(numbers.len() as u32).to_be_bytes());
        numbers.iter().for_each(|number| out.extend(number.to_be_bytes()));
    }
    out.raw(&(replaced.len() as u32).to_be_bytes());
    replaced.iter().for_each(|print| out.extend(print.to_be_bytes()));
    bake.write("definitions.bin.gz", &out)
}
