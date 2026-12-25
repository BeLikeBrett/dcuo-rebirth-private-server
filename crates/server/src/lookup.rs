//! Looking things up. The game knows abilities, effects, traits, people and texts by number, and asks the server what a
//! number is the first time it meets it. Powers this server runs itself are answered from its own rows
//! (`baked/definitions.bin.gz`); everything else from what the official servers once answered (`baked/lookups.bin.gz`),
//! found by the numbers asked for, since a game only asks for what it has not kept yet.
use crate::codec::{Read, Write};
use crate::data;
use crate::wire::{self, Map};
use std::collections::{HashMap, HashSet};

pub const REQUEST: u32 = 0x1063_0000;
pub const ANSWER: u32 = 0x1063_0001;
/// An answer has 32 lists, one for each kind of thing.
const LISTS: u8 = 32;

/// (what the game calls this question, the numbers)
pub type Asked = Vec<(u64, Vec<u32>)>;

pub fn asked(request: &[u8]) -> Option<Asked> {
    wire::open::<Map<u64, Vec<u32>>>(REQUEST, request).map(|map| map.0)
}

/// Asked questions come to the server in the order of their names.
pub fn in_order(mut asked: Asked) -> Asked {
    asked.sort_by_key(|entry| entry.0);
    asked
}

struct Group {
    numbers: Vec<u32>,
    /// The numbers its answers really say something about.
    held: HashSet<u32>,
    answers: Vec<Vec<u8>>,
    size: usize,
}

pub struct Lookup {
    /// number → (which list, the row)
    rows: HashMap<u32, Vec<(u8, Vec<u8>)>>,
    /// What every hero can do, whatever its power.
    base: HashSet<u32>,
    /// The numbers of the powers this server runs itself.
    ours: HashSet<u32>,
    /// Recorded answers about the recorded hero's own powers: ours take their place.
    replaced: HashSet<u64>,
    groups: Vec<Group>,
    exact: HashMap<Vec<u32>, usize>,
    /// number → the groups it was asked in, smallest answer first
    asked_in: HashMap<u32, Vec<usize>>,
}

/// A short fingerprint of some bytes (FNV-1a, 64 bits).
fn fingerprint(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325, |value, byte| (value ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3))
}

impl Lookup {
    pub fn load() -> Self {
        Self::read(&data::bytes("baked/definitions.bin.gz"), &data::bytes("baked/lookups.bin.gz")).expect("The download is incomplete: the lookup files are cut off.")
    }

    fn read(definitions: &[u8], library: &[u8]) -> Option<Self> {
        let mut r = Read::new(definitions);
        let mut rows: HashMap<u32, Vec<(u8, Vec<u8>)>> = HashMap::new();
        for _ in 0..r.u32()? {
            let (list, number) = (r.u8()?, r.u32()?);
            rows.entry(number).or_default().push((list, r.blob()?.to_vec()));
        }
        rows.values_mut().for_each(|found| found.sort_by_key(|row| row.0));
        let numbers = |r: &mut Read| (0..r.u32()?).map(|_| r.u32()).collect::<Option<HashSet<u32>>>();
        let (base, ours) = (numbers(&mut r)?, numbers(&mut r)?);
        let replaced = (0..r.u32()?).map(|_| Some(u64::from(r.u32()?) << 32 | u64::from(r.u32()?))).collect::<Option<_>>()?;

        let mut r = Read::new(library);
        let mut groups = Vec::new();
        for _ in 0..r.u32()? {
            let numbers = (0..r.u32()?).map(|_| r.u32()).collect::<Option<Vec<u32>>>()?;
            let held = r.raw(numbers.len())?.iter().zip(&numbers).filter(|(held, _)| **held != 0).map(|(_, number)| *number).collect();
            let answers = (0..r.u32()?).map(|_| r.blob().map(<[u8]>::to_vec)).collect::<Option<Vec<_>>>()?;
            groups.push(Group { numbers, held, size: answers.iter().map(Vec::len).sum(), answers });
        }
        let mut asked_in: HashMap<u32, Vec<usize>> = HashMap::new();
        for (n, group) in groups.iter().enumerate() {
            group.numbers.iter().for_each(|number| asked_in.entry(*number).or_default().push(n));
        }
        asked_in.values_mut().for_each(|found| found.sort_by_key(|n| groups[*n].size));
        let exact = groups.iter().enumerate().map(|(n, group)| (group.numbers.clone(), n)).collect();
        Some(Self { rows, base, ours, replaced, groups, exact, asked_in })
    }

    /// One answer with this server's own rows for these numbers, or nothing when it has none.
    fn own_rows(&self, name: u64, numbers: &[u32]) -> Option<Vec<u8>> {
        let mut lists: Vec<Vec<&[u8]>> = vec![Vec::new(); usize::from(LISTS)];
        for number in numbers {
            for (list, row) in self.rows.get(number).into_iter().flatten() {
                lists[usize::from(*list)].push(row);
            }
        }
        if lists.iter().all(Vec::is_empty) {
            return None;
        }
        let mut out = ANSWER.to_be_bytes().to_vec();
        out.extend_from_slice(&name.to_be_bytes());
        for list in lists {
            out.unsigned(list.len() as u32);
            list.into_iter().for_each(|row| out.extend_from_slice(row));
        }
        out.unsigned(0);
        Some(out)
    }

    /// The powers this server runs itself, answered from its own rows. `recorded` is what the recording answered to
    /// this question; the recorded hero's powers are taken out of it.
    fn own(&self, asked: &Asked, recorded: Option<&[Vec<u8>]>) -> Option<Vec<Vec<u8>>> {
        let mut made = Vec::new();
        for (name, numbers) in asked {
            if !numbers.iter().any(|number| self.ours.contains(number)) {
                continue;
            }
            let mut wanted: Vec<u32> = numbers.iter().copied().filter(|number| self.base.contains(number) || self.ours.contains(number)).collect();
            wanted.sort_unstable();
            wanted.dedup();
            if wanted.iter().any(|number| !self.rows.contains_key(number)) {
                return None;
            }
            made.extend(self.own_rows(*name, &wanted));
        }
        if made.is_empty() {
            return None;
        }
        let kept = recorded.unwrap_or_default().iter().filter(|answer| !(wire::kind(answer) == ANSWER && answer.len() >= 12 && self.replaced.contains(&fingerprint(&answer[12..]))));
        Some(kept.cloned().chain(made).collect())
    }

    /// The recorded groups of answers that together say what these numbers are.
    fn cover(&self, numbers: &[u32]) -> Vec<usize> {
        let mut set = numbers.to_vec();
        set.sort_unstable();
        set.dedup();
        if let Some(&group) = self.exact.get(&set) {
            if self.groups[group].held.len() == set.len() {
                return vec![group];
            }
        }
        let (mut chosen, mut covered) = (Vec::new(), HashSet::new());
        for number in numbers {
            if covered.contains(number) {
                continue;
            }
            // Nobody recorded this one: the others still get their answer, or they would stay undrawn.
            let Some(options) = self.asked_in.get(number) else { continue };
            let best = options.iter().copied().find(|group| self.groups[*group].held.contains(number)).unwrap_or(options[0]);
            if !chosen.contains(&best) {
                chosen.push(best);
            }
            covered.insert(*number);
            covered.extend(&self.groups[best].held);
        }
        chosen
    }

    pub fn recorded(&self, asked: &Asked) -> Option<Vec<Vec<u8>>> {
        let mut out = Vec::new();
        for (name, numbers) in asked {
            for group in self.cover(numbers) {
                out.extend(self.groups[group].answers.iter().map(|answer| [&ANSWER.to_be_bytes()[..], &name.to_be_bytes(), answer].concat()));
            }
        }
        (!out.is_empty()).then_some(out)
    }

    /// Our own answers, and the recorded ones for the rest: the first question of a session asks for thousands of
    /// things at once.
    pub fn answer(&self, asked: &Asked, recorded: Option<&[Vec<u8>]>) -> Option<Vec<Vec<u8>>> {
        let Some(mut out) = self.own(asked, recorded).filter(|own| !own.is_empty()) else { return self.recorded(asked) };
        let rest: Asked = asked.iter().filter_map(|(name, numbers)| {
            let left: Vec<u32> = numbers.iter().copied().filter(|number| !self.base.contains(number) && !self.ours.contains(number)).collect();
            (!left.is_empty()).then_some((*name, left))
        }).collect();
        if !rest.is_empty() {
            out.extend(self.recorded(&in_order(rest)).unwrap_or_default());
        }
        Some(out)
    }
}
