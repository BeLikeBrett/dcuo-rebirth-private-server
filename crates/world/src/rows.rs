//! What the game looks up by number: abilities, effects, traits and their pages, and the names of powers and of
//! ways to move. The official server answers a lookup with rows of these six lists; here are the rows, field by
//! field as the game reads them. Fields named by a number are carried as they are; nobody needed to know them yet.
use server::character::Label;
use server::codec::Read;
use server::wire::{Map, Text, Wire, S};

/// The lists a row can be in, by the place of the list in an answer.
pub const TRAITS: u8 = 4;
pub const PAGES: u8 = 5;
pub const ABILITIES: u8 = 10;
pub const EFFECTS: u8 = 11;
pub const MOVEMENTS: u8 = 13;
pub const POWERS: u8 = 14;
/// An answer has this many lists. Most are empty; one that is not and is none of ours can't be read.
const LISTS: u8 = 32;
const ANSWER: [u8; 4] = [0x10, 0x63, 0x00, 0x01];

/// When an effect of an ability counts. Only "always" and "while moving this way" were ever seen.
#[derive(Clone, Debug, PartialEq)]
pub enum Predicate {
    Always,
    Moving(u8, u8, u32),
}

impl Wire for Predicate {
    fn put(&self, out: &mut Vec<u8>) {
        match self {
            Predicate::Always => u32::MAX.put(out),
            Predicate::Moving(a, b, mode) => (0xa7u32, *a, *b, *mode).put(out),
        }
    }
    fn take(r: &mut Read) -> Option<Self> {
        match u32::take(r)? {
            u32::MAX => Some(Predicate::Always),
            0xa7 => Some(Predicate::Moving(u8::take(r)?, u8::take(r)?, u32::take(r)?)),
            _ => None,
        }
    }
}

/// A list that was empty every time. With something in it, nobody knows how to read on.
#[derive(Clone, Debug, PartialEq)]
pub struct Empty;

impl Wire for Empty {
    fn put(&self, out: &mut Vec<u8>) {
        out.push(0x10);
    }
    fn take(r: &mut Read) -> Option<Self> {
        (r.unsigned()? == 0).then_some(Empty)
    }
}

type Texts = Map<u32, (Text, Text)>;

server::wire! {
    /// What the game shows of an ability: its name, its description and its icon.
    pub struct Shown { predicate: Predicate, name: Label, halves: [u16; 2], description: Label, icon: Text, raw_c8: Text }

    pub struct Ability {
        identifier: u32,
        /// How much power it costs, and how much supercharge.
        cost: u16,
        word_06: u16,
        supercharge: u16,
        word_0a: u16,
        word_0c: u32,
        word_10: u32,
        word_14: u16,
        word_16: u16,
        cooldown_ms: u32,
        /// How far it reaches, as the bits of a float.
        reach: u32,
        /// The effect of the cast, and a second one.
        effect: Text,
        effect_2: Text,
        word_58: u32,
        word_5c: u32,
        /// The move the hero makes.
        animation: u32,
        word_64: u32,
        word_68: u32,
        word_6c: u32,
        word_70: u32,
        integer_74: S,
        byte_78: u8,
        word_7c: u32,
        byte_80: u8,
        word_82: u16,
        vector_84: Vec<(u32, u32)>,
        word_a4: u32,
        integer_a8: S,
        integer_ac: S,
        integer_b0: S,
        word_b4: u32,
        integer_b8: S,
        word_bc: u32,
        raw_c0: Text,
        word_dc: u32,
        word_e0: u32,
        word_e4: u32,
        byte_e8: u8,
        map_ec: Map<u32, Vec<Label>>,
        set_114: Vec<u32>,
        set_13c: Vec<u32>,
        map_164: Map<u32, Vec<u32>>,
        set_18c: Vec<u32>,
        word_1b4: u32,
        shown: Shown,
        more_shown: Vec<Shown>,
        integer_2c4: S,
        set_2c8: Vec<u32>,
        set_2f0: Vec<u32>,
        set_318: Vec<u32>,
        set_340: Vec<u32>,
        /// Effects by name; the first is what shows where a hit lands.
        effects: Vec<Text>,
        word_390: u32,
    }

    pub struct Effect {
        identifier: u32,
        label_04: Text,
        label_20: Text,
        map_3c: Texts,
        map_64: Map<u32, Texts>,
        map_8c: Texts,
        map_b4: Texts,
        map_dc: Texts,
        map_104: Texts,
        map_12c: Map<u32, Texts>,
        map_154: Map<u32, Map<u32, Texts>>,
        map_17c: Map<u32, Texts>,
        map_1a4: Texts,
    }

    /// One line of the Traits menu: what a hero can have, from which level.
    pub struct Trait {
        identifier: u32,
        page: u32,
        rank_min: i32,
        rank_max: i32,
        point_cost: i32,
        word_14: u32,
        word_18: u32,
        integer_1c: i32,
        level: i32,
        integer_24: i32,
        word_28: u32,
        overrides: Empty,
        abilities: Vec<u32>,
        integer_74: i32,
        /// Name, description, icon.
        text: (Label, Label, Text),
        references: Empty,
        prerequisites: Empty,
        literal: u8,
    }

    /// A page of the Traits menu.
    pub struct Page {
        identifier: u32,
        integer_04: S,
        integer_08: S,
        word_0c: u32,
        group_10: u16,
        name: Label,
        description: Label,
        icon: Text,
        raw_d8: Text,
        raw_f4: Text,
        overrides: Empty,
        predicate: u32,
    }

    /// The name of a power or of a way to move.
    pub struct Named { identifier: u32, name: Label }
}

impl Ability {
    /// A row as the game itself makes an empty one. It shows nothing and does nothing yet.
    pub fn empty() -> Self {
        // An empty text of the game's own kind, not one of the kind the official server writes.
        let nothing = Label { u8_00: 0, u8_01: 0, i32_04: S(22), text: Vec::new(), more: Some((1, u64::MAX, Vec::new())) };
        let shown = Shown { predicate: Predicate::Always, name: nothing.clone(), halves: [0xffff, 0xffff], description: nothing, icon: Vec::new(), raw_c8: Vec::new() };
        let none = u32::MAX;
        Self {
            identifier: none, cost: 0, word_06: 0, supercharge: 0, word_0a: 0, word_0c: 0, word_10: 0, word_14: 0, word_16: 0, cooldown_ms: 0, reach: 0, effect: Vec::new(),
            effect_2: Vec::new(), word_58: none, word_5c: none, animation: none, word_64: none, word_68: none, word_6c: none, word_70: none, integer_74: S(0), byte_78: 1,
            word_7c: 10, byte_80: 0, word_82: 0xffff, vector_84: Vec::new(), word_a4: none, integer_a8: S(9), integer_ac: S(0), integer_b0: S(-1), word_b4: 0,
            integer_b8: S(-1), word_bc: 1f32.to_bits(), raw_c0: Vec::new(), word_dc: none, word_e0: none, word_e4: 0, byte_e8: 0, map_ec: Map(Vec::new()), set_114: Vec::new(),
            set_13c: Vec::new(), map_164: Map(Vec::new()), set_18c: Vec::new(), word_1b4: none, shown, more_shown: Vec::new(), integer_2c4: S(-1), set_2c8: Vec::new(),
            set_2f0: Vec::new(), set_318: Vec::new(), set_340: Vec::new(), effects: Vec::new(), word_390: (-1f32).to_bits(),
        }
    }

    pub fn name(&self) -> String {
        String::from_utf8_lossy(&self.shown.name.text).into_owned()
    }

    pub fn icon(&self) -> String {
        String::from_utf8_lossy(&self.shown.icon).into_owned()
    }
}

/// One recorded answer: the rows of each of our six lists.
#[derive(Default)]
pub struct Answer {
    pub traits: Vec<Trait>,
    pub pages: Vec<Page>,
    pub abilities: Vec<Ability>,
    pub effects: Vec<Effect>,
    pub movements: Vec<Named>,
    pub powers: Vec<Named>,
}

/// A list of an answer, if no number is in it twice.
fn list<T: Wire>(r: &mut Read, number: impl Fn(&T) -> u32) -> Option<Vec<T>> {
    let rows = Vec::<T>::take(r)?;
    let mut numbers: Vec<u32> = rows.iter().map(number).collect();
    numbers.sort_unstable();
    numbers.windows(2).all(|pair| pair[0] != pair[1]).then_some(rows)
}

impl Answer {
    /// None: something in it can't be read, so nothing of it is taken.
    pub fn read(answer: &[u8]) -> Option<Self> {
        let mut r = Read::new(answer.strip_prefix(&ANSWER)?);
        // Which question it answers. That is of the session, not of the game's content.
        u64::take(&mut r)?;
        let mut out = Self::default();
        for place in 0..LISTS {
            let mut ahead = r;
            if ahead.unsigned()? == 0 {
                r = ahead;
                continue;
            }
            match place {
                TRAITS => out.traits = list(&mut r, |row: &Trait| row.identifier)?,
                PAGES => out.pages = list(&mut r, |row: &Page| row.identifier)?,
                ABILITIES => out.abilities = list(&mut r, |row: &Ability| row.identifier)?,
                EFFECTS => out.effects = list(&mut r, |row: &Effect| row.identifier)?,
                MOVEMENTS => out.movements = list(&mut r, |row: &Named| row.identifier)?,
                POWERS => out.powers = list(&mut r, |row: &Named| row.identifier)?,
                _ => return None,
            }
        }
        // Last comes a list of numbers the game should forget. A recorded answer with one is not understood.
        (r.unsigned()? == 0 && r.rest.is_empty()).then_some(out)
    }
}

/// The bytes of a row, if reading them gives the same row again: only then is it sure that all of it was read.
pub fn bytes<T: Wire + PartialEq>(row: &T) -> Option<Vec<u8>> {
    let bytes = row.bytes();
    (T::read(&bytes).as_ref() == Some(row)).then_some(bytes)
}

/// All rows the server answers lookups with, by list and number, in the order they came.
#[derive(Default, Clone)]
pub struct Rows(Vec<(u8, u32, Vec<u8>)>);

impl Rows {
    pub fn has(&self, list: u8, number: u32) -> bool {
        self.0.iter().any(|row| (row.0, row.1) == (list, number))
    }

    /// Adds a row. A row that is there already has to be the same one.
    pub fn add<T: Wire + PartialEq>(&mut self, list: u8, number: u32, row: &T) -> Result<(), String> {
        let bytes = bytes(row).ok_or_else(|| format!("the row {number} of list {list} can't be read back as it was written"))?;
        match self.0.iter().find(|known| (known.0, known.1) == (list, number)) {
            Some(known) if known.2 != bytes => Err(format!("there are two different rows {number} in list {list}")),
            Some(_) => Ok(()),
            None => {
                self.0.push((list, number, bytes));
                Ok(())
            }
        }
    }

    /// The rows of a recorded answer: all of them, or none when one can't be taken.
    pub fn add_answer(&mut self, answer: &Answer) {
        let mut with = self.clone();
        let pages_plain = answer.pages.iter().all(|page| page.predicate == u32::MAX);
        let added = answer.traits.iter().try_for_each(|row| with.add(TRAITS, row.identifier, row))
            .and_then(|()| answer.pages.iter().try_for_each(|row| with.add(PAGES, row.identifier, row)))
            .and_then(|()| answer.abilities.iter().try_for_each(|row| with.add(ABILITIES, row.identifier, row)))
            .and_then(|()| answer.effects.iter().try_for_each(|row| with.add(EFFECTS, row.identifier, row)))
            .and_then(|()| answer.movements.iter().try_for_each(|row| with.add(MOVEMENTS, row.identifier, row)))
            .and_then(|()| answer.powers.iter().try_for_each(|row| with.add(POWERS, row.identifier, row)));
        if pages_plain && added.is_ok() {
            *self = with;
        }
    }

    /// List by list, as the server's file holds them.
    pub fn in_order(&self) -> impl Iterator<Item = &(u8, u32, Vec<u8>)> {
        [TRAITS, PAGES, ABILITIES, EFFECTS, MOVEMENTS, POWERS].into_iter().flat_map(move |list| self.0.iter().filter(move |row| row.0 == list))
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(abilities: &[Ability], movements: &[Named]) -> Vec<u8> {
        let mut out = ANSWER.to_vec();
        out.extend(0u64.to_be_bytes());
        for place in 0..LISTS {
            match place {
                ABILITIES => abilities.to_vec().put(&mut out),
                MOVEMENTS => movements.to_vec().put(&mut out),
                _ => out.push(0x10),
            }
        }
        out.push(0x10);
        out
    }

    #[test]
    fn an_answer_reads_back_row_by_row() {
        let row = Ability { identifier: 7, ..Ability::empty() };
        let named = Named { identifier: 9, name: Label::new(b"Flight") };
        let read = Answer::read(&answer(&[row.clone()], &[named.clone()])).expect("an answer of two rows");
        assert_eq!((read.abilities, read.movements), (vec![row.clone()], vec![named]));
        assert!(read.traits.is_empty() && read.effects.is_empty());
        // The same number twice in one list, or anything after the end: nothing of it is taken.
        assert!(Answer::read(&answer(&[row.clone(), row.clone()], &[])).is_none());
        assert!(Answer::read(&[answer(&[row], &[]), vec![0]].concat()).is_none());
    }

    #[test]
    fn two_different_rows_with_one_number_are_refused() {
        let mut rows = Rows::default();
        let row = Ability { identifier: 1, ..Ability::empty() };
        assert!(rows.add(ABILITIES, 1, &row).is_ok() && rows.add(ABILITIES, 1, &row).is_ok());
        assert!(rows.add(ABILITIES, 1, &Ability { cost: 5, ..row }).is_err());
        assert_eq!(rows.len(), 1);
    }
}
