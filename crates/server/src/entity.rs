//! What an area's server tells the game about the people and things it moves itself: here is one, it moved, it is
//! hurt, it burns, it is gone. Every function makes one command; several go into a frame.
use crate::codec::Write;
use crate::fields::Fields;
use crate::interest::{self, Appear, Change};
use crate::part::Part;
use crate::store::Pool;
use crate::world_dist::hypot;
use crate::world_script::Person;
use crate::{avatar, holds, wire};

pub const GONE: u32 = 0x1003_0003;
const EFFECT_ON: u32 = 0x1003_0007;
const EFFECT_OFF: u32 = 0x1003_000e;
const EFFECT: u32 = 0x1003_0008;
/// Nobody.
pub const NOBODY: u64 = u64::MAX;
/// The part that holds where somebody is and how it moves, and in it: the clock, direction, heading, speed, place.
const MOVEMENT: i32 = 2;
const CLOCK: u8 = 17;
const PLACE: u8 = 22;
/// Commands in one frame when they are not all of one sort. More and the game dropped some.
const PER_FRAME: usize = 8;
/// What the official server sends as something breaks or dies for good: no health, then this.
pub const DYING: [(i32, &[u8]); 2] = [(8, &[1, 3, 0, 0, 0, 0, 0, 0, 0, 0]), (38, &[1, 0, 1])];

/// The last bytes of a float: how the game writes directions and speeds. Larger than a half float can be is the largest.
fn half(value: f64) -> u16 {
    holds::half(value.clamp(-65504., 65504.))
}

fn floats(at: [f64; 3]) -> [u32; 3] {
    at.map(|v| (v as f32).to_bits())
}

/// Where somebody is now and how fast it goes where. The game moves it on by itself until it hears otherwise.
pub fn moved(key: u64, at: [f64; 3], velocity: [f64; 3], frame: i64) -> Change {
    let speed = hypot(velocity[0], velocity[1]);
    let mut fields = Fields::new().signed(CLOCK, frame as i32);
    if speed > 1e-3 {
        let way = [half(velocity[0] / speed), half(velocity[1] / speed), half(0.)];
        fields = fields.halves(13, way).halves(14, way);
    }
    Change { key, part: MOVEMENT, data: fields.halves(21, velocity.map(half)).three(PLACE, floats(at)).done() }
}

/// Somebody appears at `at`. A recorded body carries the official server's clock, thousands of ticks in; with it
/// every move we send afterwards would look older than the body, and the game would not show them.
pub fn appears(person: &Person, at: [f64; 3], frame: i64) -> Vec<u8> {
    let mut body = Appear { key: person.key, since: frame.max(0) as u32, ..person.body.clone() };
    if person.moves {
        let (mut clock, place) = (Vec::new(), floats(at).iter().flat_map(|v| v.to_be_bytes()).collect::<Vec<u8>>());
        clock.signed(frame as i32);
        for part in body.parts.iter_mut().filter(|part| part.0 == MOVEMENT) {
            let Some(read) = Part::read(MOVEMENT, &part.1) else {
                eprintln!("the body of {} can't be placed", person.ordinal);
                continue;
            };
            let fields = read.0.iter().map(|&(field, value)| (field, match field { CLOCK => &clock[..], PLACE => &place[..], _ => value })).collect();
            part.1 = Part(fields).write();
        }
    }
    command(|out| body.write(out))
}

/// It is gone from the map.
pub fn gone(key: u64, frame: i64) -> Vec<u8> {
    let mut out = GONE.to_be_bytes().to_vec();
    out.signed(1).key(key).signed(1).unsigned(frame as u32);
    out
}

pub fn health(key: u64, current: i64, maximum: i64) -> Change {
    Change { key, part: 8, data: avatar::health(Pool { current, maximum }) }
}

/// Something that burns or glows on somebody until it is told to stop. There is one such place on everybody: a new
/// one takes the old one's.
pub fn effect_on(key: u64, effect: &[u8]) -> Vec<u8> {
    let mut out = EFFECT_ON.to_be_bytes().to_vec();
    out.key(key).text(effect).raw(&[1]).signed(0);
    out
}

pub fn effect_off(key: u64) -> Vec<u8> {
    let mut out = EFFECT_OFF.to_be_bytes().to_vec();
    out.key(key).signed(0);
    out
}

/// Something that flashes once on `key`, aimed at `other`.
pub fn effect(key: u64, effect: &[u8], other: u64) -> Vec<u8> {
    let mut out = EFFECT.to_be_bytes().to_vec();
    out.key(key).key(other).raw(&[0; 18]).text(effect).raw(&[0x3c, 0, 0xff, 0xff, 0xff, 0xff]).signed(0);
    out
}

pub fn command(write: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let mut out = Vec::new();
    write(&mut out);
    out
}

pub fn change(change: &Change) -> Vec<u8> {
    command(|out| change.write(out))
}

/// One frame of changes.
pub fn changes(changes: &[Change]) -> Vec<u8> {
    interest::frame(&changes.iter().flat_map(change).collect::<Vec<u8>>())
}

/// One frame of finished commands.
pub fn frame(commands: &[Vec<u8>]) -> Vec<u8> {
    interest::frame(&commands.concat())
}

/// Finished commands of any sort, a few to a frame.
pub fn frames(commands: &[Vec<u8>]) -> Vec<Vec<u8>> {
    commands.chunks(PER_FRAME).map(frame).collect()
}

/// A number the game keeps as two halves.
pub fn pair(key: u64) -> (wire::S, wire::S) {
    (wire::S((key >> 32) as i32), wire::S(key as i32))
}
