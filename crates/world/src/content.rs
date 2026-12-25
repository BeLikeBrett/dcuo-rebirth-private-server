//! Who and what stands on a map, out of the recorded connection to its official area server. A recording is one
//! session: people and things come and go as the recorded player moves, and other players walk through. Here it is
//! only a source: everything that ever appeared is taken once, as it first looked, without the other players and
//! without what somebody fired or cast.
use crate::exchanges;
use server::codec::{Read, Write};
use server::interest::{self, Appear};
use server::part::Part;

/// The game asks the area for its clock when it connects. The answer is the clock and everything that stands there.
pub const CLOCK_REQUEST: [u8; 4] = [0x10, 0x0e, 0x00, 0x29];
const CLOCK_ANSWER: [u8; 4] = [0x10, 0x0e, 0x00, 0x2a];
/// How many bodies go in one frame of the answer.
const PER_FRAME: usize = 24;
pub const MOVEMENT: i32 = 2;
pub const PLACE: i32 = 3;
const LOOKS: i32 = 5;
const OBJECT: i32 = 6;
pub const HEALTH: i32 = 8;
const ICON: i32 = 25;
/// Only other players' heroes have this part: a full list of what they wear.
const PLAYER: i32 = 46;
const KIND: i32 = 58;
const STATE: i32 = 59;
/// Parts of what was only there for a moment: shots, dropped things, force fields.
const PASSING: [i32; 2] = [14, 30];
/// In the movement part: the clock the body appeared at.
const SINCE: u8 = 17;
/// In the health part: how much there is now, and at most.
pub const HEALTH_NOW: u8 = 3;
pub const HEALTH_MOST: u8 = 4;

/// Every body in one frame, in order. A frame is a run of commands without lengths, so one command nobody can read
/// ends the reading of the rest. A body checks itself (a length, packed, a strict layout), so this looks for the
/// start of one everywhere and keeps each that reads to its end.
fn bodies_in(commands: &[u8]) -> Vec<Appear> {
    let (mut out, mut at) = (Vec::new(), 0);
    while let Some(found) = commands[at..].windows(4).position(|head| head == interest::APPEAR) {
        let mut r = Read::new(&commands[at + found + 4..]);
        match Appear::read(&mut r) {
            Some(body) => {
                out.push(body);
                at = commands.len() - r.rest.len();
            }
            None => at += found + 1,
        }
    }
    out
}

/// The body with this server's clock at zero. A recorded one says "appeared at tick 2437297" of the official
/// server's clock; ours starts at zero and the game shows nobody whose moment has not come.
fn at_zero(mut body: Appear) -> Appear {
    for part in body.parts.iter_mut().filter(|part| part.0 == MOVEMENT) {
        if let Some(mut fields) = Part::read(MOVEMENT, &part.1) {
            fields.0.iter_mut().filter(|field| field.0 == SINCE).for_each(|field| field.1 = &[0x10]);
            part.1 = fields.write();
        }
    }
    body.since = 0;
    body
}

pub struct Content {
    pub bodies: Vec<Appear>,
}

impl Content {
    /// `recording` is the file's name, for complaints.
    pub fn read(messages: &[(bool, Vec<u8>)], recording: &str) -> Result<Self, String> {
        let mut first: Vec<Appear> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for (_, plain) in messages.iter().filter(|(from_game, plain)| !from_game && plain.starts_with(&interest::FRAME)) {
            let commands = Read::new(&plain[4..]).blob().ok_or_else(|| format!("{recording}: a frame of an area is cut off."))?;
            first.extend(bodies_in(commands).into_iter().filter(|body| seen.insert(body.key)));
        }
        let stays = |body: &Appear| body.part(PLAYER).is_none() && PASSING.iter().all(|&part| body.part(part).is_none());
        Ok(Self { bodies: first.into_iter().filter(stays).map(at_zero).collect() })
    }

    /// What a game gets when it asks the area for its clock the first time, as a file the server reads like a
    /// recorded connection: one kind of request, asked once, with these answers.
    pub fn opening(&self) -> Vec<u8> {
        let mut clock = CLOCK_ANSWER.to_vec();
        // The game takes no clock whose second field is 0.
        clock.signed(0).raw(&[1]);
        let mut answers = vec![clock];
        for bodies in self.bodies.chunks(PER_FRAME) {
            let mut commands = Vec::new();
            bodies.iter().for_each(|body| body.write(&mut commands));
            answers.push(interest::frame(&commands));
        }
        exchanges::bytes(&[], &vec![(CLOCK_REQUEST.to_vec(), vec![(Vec::new(), answers)])])
    }
}

pub fn floats(bytes: &[u8]) -> Option<[f32; 3]> {
    let number = |at: usize| Some(f32::from_bits(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?)));
    Some([number(0)?, number(4)?, number(8)?])
}

/// The first place this byte is at, from `from` on.
fn after(data: &[u8], byte: u8, from: usize) -> Option<usize> {
    data.get(from..)?.iter().position(|&b| b == byte).map(|at| from + at)
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

/// What a body says about somebody or something.
pub struct Facts<'a> {
    body: &'a Appear,
    pub key: u64,
    pub at: Option<[f32; 3]>,
    pub is_player: bool,
    /// Which kind of person it is. A thing has none.
    pub kind: Option<u32>,
    pub side: Option<u32>,
    /// Those who stand together.
    pub squad: Option<u64>,
    /// How much health it has at most.
    pub health: Option<u64>,
}

impl<'a> Facts<'a> {
    /// None: the body is not made as every body seen so far was.
    pub fn read(body: &'a Appear) -> Option<Self> {
        let part = |part: i32| body.part(part).filter(|data| !data.is_empty());
        let place = part(PLACE).or(part(MOVEMENT));
        let at = place.filter(|place| place.len() >= 12).and_then(|place| floats(&place[place.len() - 12..]));
        let health = body.part(HEALTH).and_then(|data| Part::read(HEALTH, data)).and_then(|part| part.get(HEALTH_MOST)).and_then(|most| Some(u64::from_be_bytes(most.rest.get(..8)?.try_into().ok()?)));
        let (mut kind, mut side) = (None, None);
        if let Some(looks) = part(KIND) {
            // Its fields are found by the bytes that number them: 7, then 8 (the level, which nobody here needs), then 10.
            let level = after(looks, 8, after(looks, 7, 14)?)? + 1;
            let mut r = Read::new(&looks[level..]);
            r.signed()?;
            kind = Some(u32_at(looks, after(looks, 10, looks.len() - r.rest.len())? + 1)?);
            let looks = body.part(LOOKS)?;
            side = Some(u32_at(looks, after(looks, 8, after(looks, 7, 14)?)? + 1)?);
        }
        let icon = body.part(ICON).unwrap_or(&[]);
        let squad = match icon.windows(2).position(|pair| pair == [0x02, 0x34]).filter(|&at| at > 0) {
            Some(at) => Some(Read::new(&icon[at + 1..]).key()?),
            None => None,
        };
        Some(Self { body, key: body.key, at, is_player: body.part(PLAYER).is_some(), kind, side, squad, health })
    }

    /// A thing carries the number of its kind somewhere in what it looks like.
    pub fn is_kind(&self, kind: u32) -> bool {
        match self.kind.filter(|&own| own != 0) {
            Some(own) => own == kind,
            None => {
                let looks: Vec<u8> = [PLACE, OBJECT, STATE].iter().flat_map(|&part| self.body.part(part).unwrap_or(&[]).iter().copied()).collect();
                looks.windows(4).any(|bytes| bytes == kind.to_be_bytes())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(key: u64, parts: Vec<(i32, Vec<u8>)>) -> Appear {
        Appear { number: 1, key, parts, since: 2_437_297 }
    }

    #[test]
    fn bodies_are_found_between_what_nobody_can_read() {
        let mut movement = vec![2, 17];
        movement.signed(2_437_297).raw(&[22]).raw(&[0x42, 0x28, 0, 0, 0x42, 0x29, 0, 0, 0x42, 0x2a, 0, 0]);
        let (thing, player, shot) = (body(7, vec![(MOVEMENT, movement)]), body(8, vec![(PLAYER, vec![0])]), body(9, vec![(14, vec![0])]));
        let mut commands = vec![0x10, 0x03, 0x00, 0x09, 1, 2, 3];
        [&thing, &player, &shot, &thing].iter().for_each(|body| body.write(&mut commands));
        let frame = interest::frame(&commands);
        let content = Content::read(&[(false, frame.clone()), (true, frame.clone())], "test").unwrap();
        // Once, without the player and the shot, and on this server's clock.
        assert_eq!(content.bodies.iter().map(|body| (body.key, body.since)).collect::<Vec<_>>(), [(7, 0)]);
        let fields = Part::read(MOVEMENT, content.bodies[0].part(MOVEMENT).unwrap()).unwrap();
        assert_eq!(fields.get(SINCE).and_then(|mut since| since.signed()), Some(0));
        assert_eq!(Facts::read(&content.bodies[0]).and_then(|facts| facts.at), Some([42.0, 42.25, 42.5]));
        // A frame cut off anywhere is a complaint or fewer bodies, never a crash.
        for size in 0..frame.len() {
            let _ = Content::read(&[(false, frame[..size].to_vec())], "test");
        }
    }
}
