//! The ship's hint cards for heroes with another power than the recorded one. The recording was made with a Fire
//! hero, and some cards name Fire's first two abilities. Those cards are written again for each power of our own:
//! its name and its first two abilities in place of Fire's, nothing else changed.
use crate::bake::Bake;
use crate::lists;
use crate::sets::Sets;
use serde_json::{json, Value};
use server::codec::{Read, Write};

const HINT: [u8; 4] = [0x10, 0x0e, 0x02, 0x12];
/// A card with one of these is about Fire.
const FIRE_WORDS: [&[u8]; 4] = [b"Detonate", b"Flashpoint", b"Fire Abilit", b"Fire Powers"];
const FIRE_FIRST: &[u8] = b"Detonate";
const FIRE_SECOND: &[u8] = b"Flashpoint";
/// What the card says Fire's first ability does, after "Use Detonate ".
const FIRE_DOES: &[u8] = b"to spread scorching flames that damage enemies near your target.";

/// A power's own words for the cards.
struct Words {
    power: &'static [u8],
    first: Vec<u8>,
    second: Vec<u8>,
    first_does: Vec<u8>,
}

pub struct Hints(Vec<Words>);

fn replaced(text: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    let (mut out, mut rest) = (Vec::new(), text);
    while let Some(at) = rest.windows(from.len()).position(|part| part == from) {
        out.extend_from_slice(&rest[..at]);
        out.extend_from_slice(to);
        rest = &rest[at + from.len()..];
    }
    out.extend_from_slice(rest);
    out
}

/// Every readable text in a card: where its length starts, where the text starts and where it ends. A text is three
/// letters or more, with a length written in at most three bytes.
fn texts(card: &[u8]) -> Vec<(usize, usize, usize)> {
    let readable = |b: &u8| (32..127).contains(b) || [9, 10, 13].contains(b);
    let (mut out, mut at) = (Vec::new(), 4);
    while at < card.len() {
        let mut r = Read::new(&card[at..]);
        let start = r.unsigned().map(|size| (size as usize, card.len() - r.rest.len())).filter(|&(size, start)| start - at <= 3 && (3..=4096).contains(&size) && start + size <= card.len());
        match start.filter(|&(size, start)| card[start..start + size].iter().all(readable)) {
            Some((size, start)) => {
                out.push((at, start, start + size));
                at = start + size;
            }
            None => at += 1,
        }
    }
    out
}

impl Hints {
    pub fn read(bake: &Bake) -> Result<Self, String> {
        let sets = Sets::read(bake)?;
        let two = |list: &str, names: Vec<&String>| match names[..] {
            [first, second, ..] => Ok((first.clone().into_bytes(), second.clone().into_bytes())),
            _ => Err(format!("{list} has fewer than two abilities, and the ship's cards name two.")),
        };
        let hope = two("hope.json", sets.hope.powers.iter().map(|power| &power.name).collect())?;
        let rage = two("rage.json", sets.rage.powers.iter().map(|power| &power.name).collect())?;
        // "Deals damage to one enemy." goes after "Use Revenge - ".
        let does = sets.rage.powers[0].description.trim_end_matches('.');
        let does = if does.is_empty() { String::new() } else { format!("{}{}.", does.chars().take(1).flat_map(char::to_lowercase).collect::<String>(), does.chars().skip(1).collect::<String>()) };
        Ok(Self(vec![
            Words { power: b"Hope", first: hope.0, second: hope.1, first_does: sets.hope.hint.into_bytes() },
            Words { power: b"Rage", first: rage.0, second: rage.1, first_does: does.into_bytes() },
        ]))
    }

    /// For a card about Fire: the card for each other power, by the power's name. None: the card is for everybody.
    pub fn others(&self, card: &[u8]) -> Option<Value> {
        let about_fire = card.starts_with(&HINT) && FIRE_WORDS.iter().any(|word| card.windows(word.len()).any(|part| part == *word));
        about_fire.then(|| Value::Object(self.0.iter().map(|words| (lists::text(words.power), json!(lists::hexed(&words.card(card))))).collect()))
    }
}

impl Words {
    fn card(&self, fire: &[u8]) -> Vec<u8> {
        let (mut out, mut last) = (Vec::new(), 0);
        for (length, start, end) in texts(fire) {
            let text = replaced(&fire[start..end], FIRE_DOES, &[&b"- "[..], &self.first_does[..]].concat());
            let text = replaced(&replaced(&text, FIRE_FIRST, &self.first), FIRE_SECOND, &self.second);
            let text = replaced(&text, b">Fire<", &[&b">"[..], self.power, &b"<"[..]].concat());
            if text != fire[start..end] {
                out.raw(&fire[last..length]).text(&text);
                last = end;
            }
        }
        out.raw(&fire[last..]);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_about_fire_is_written_for_another_power() {
        let card = |text: &[u8]| {
            let mut out = HINT.to_vec();
            out.raw(&[0, 1]).text(text).raw(&[9]);
            out
        };
        let words = Words { power: b"Rage", first: b"Revenge".to_vec(), second: b"Violence".to_vec(), first_does: b"deals damage.".to_vec() };
        let fire = card(b"Use Detonate to spread scorching flames that damage enemies near your target. Then Flashpoint, a >Fire< power.");
        assert_eq!(words.card(&fire), card(b"Use Revenge - deals damage. Then Violence, a >Rage< power."));
        let hints = Hints(vec![words]);
        assert!(hints.others(&fire).is_some() && hints.others(&card(b"Hold the button to open the door.")).is_none());
    }
}
