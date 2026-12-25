//! Reads a frame of the official server command by command. A frame is a run of commands without lengths, so
//! a command can only be stepped over by reading it. The kinds read here are the ones seen in every recording so
//! far; where one of another kind sits, reading goes on at the next place from which known commands follow each
//! other again.
use server::codec::{Read, Write};
use server::entity_report::{Activate, Report};
use server::interest::{Appear, Change, APPEAR, CHANGE, FRAME};
use server::wire::Wire;

const GONE: [u8; 4] = [0x10, 0x03, 0x00, 0x03];
const EFFECT_ON: [u8; 4] = [0x10, 0x03, 0x00, 0x07];
const EFFECT_OFF: [u8; 4] = [0x10, 0x03, 0x00, 0x0e];
const EFFECT: [u8; 4] = [0x10, 0x03, 0x00, 0x08];
const REPORT: [u8; 4] = [0x10, 0x03, 0x00, 0x09];
const ACTIVATE: [u8; 4] = [0x10, 0x0e, 0x00, 0x10];
const ANIMATION: [u8; 4] = [0x10, 0x03, 0x00, 0x0c];
const DEACTIVATE: [u8; 4] = [0x10, 0x0e, 0x00, 0x11];
const KNOCKBACK: [u8; 4] = [0x10, 0x0e, 0x00, 0x08];
const USE_BEGINS: [u8; 4] = [0x10, 0x0e, 0x00, 0xe3];
const USE_DONE: [u8; 4] = [0x10, 0x0e, 0x00, 0xe6];
const KINDS: [[u8; 4]; 13] = [APPEAR, CHANGE, GONE, EFFECT_ON, EFFECT_OFF, EFFECT, REPORT, ACTIVATE, ANIMATION, DEACTIVATE, KNOCKBACK, USE_BEGINS, USE_DONE];
/// No text in a command is longer.
const LONGEST: usize = 0x1000;

pub enum Command {
    Appear(Appear),
    Change(Change),
    /// Somebody or something left the hero's sight, or the world.
    Gone(u64),
    Report(Report),
    /// A kind nobody here asks about.
    Other,
}

/// What a command is made of, for the kinds that are only stepped over.
enum Field {
    Key,
    Signed,
    Text,
    /// So many bytes of numbers with a fixed width.
    Fixed(usize),
}
use Field::{Fixed, Key, Signed, Text};

fn text<'a>(r: &mut Read<'a>) -> Option<&'a [u8]> {
    r.text().filter(|text| text.len() <= LONGEST)
}

fn step_over(r: &mut Read, fields: &[Field]) -> Option<()> {
    fields.iter().try_for_each(|field| match field {
        Key => r.key().map(drop),
        Signed => r.signed().map(drop),
        Text => text(r).map(drop),
        Fixed(size) => r.raw(*size).map(drop),
    })
}

/// The command at the start of `r`, which then stands behind it.
fn command(r: &mut Read) -> Option<Command> {
    let whole = r.rest;
    let kind: [u8; 4] = r.raw(4)?.try_into().ok()?;
    let fields: &[Field] = match kind {
        APPEAR => return Appear::read(r).map(Command::Appear),
        CHANGE => return Change::read(r).map(Command::Change),
        GONE => {
            r.signed()?;
            let key = r.key()?;
            r.signed()?;
            return r.unsigned().map(|_| Command::Gone(key));
        }
        EFFECT_ON | EFFECT_OFF => {
            // These two were only ever seen written the shortest way; anything else is taken for something unknown.
            let mut again = kind.to_vec();
            again.key(r.key()?);
            if kind == EFFECT_ON {
                again.text(text(r)?).raw(&[r.u8()?]);
            }
            again.signed(r.signed()?);
            return whole.starts_with(&again).then_some(Command::Other);
        }
        REPORT => return Report::take(r).filter(|report| [&report.blow.raw_20, &report.blow.raw_3c, &report.blow.raw_58].iter().all(|text| text.len() <= LONGEST)).map(Command::Report),
        ACTIVATE => return Activate::take(r).filter(|cast| cast.activation.first.len() <= LONGEST && cast.activation.second.len() <= LONGEST).map(|_| Command::Other),
        EFFECT => &[Key, Key, Fixed(18), Text, Fixed(6), Signed],
        ANIMATION => &[Text, Text, Key, Signed, Signed, Fixed(1)],
        DEACTIVATE => &[Key, Fixed(6), Signed, Signed, Signed, Fixed(24), Signed],
        KNOCKBACK => &[Key, Fixed(20), Signed, Signed, Fixed(2)],
        USE_BEGINS => &[Key, Key, Text, Text, Text, Signed, Signed, Fixed(7)],
        USE_DONE => &[Key, Key, Signed, Fixed(4)],
        _ => return None,
    };
    step_over(r, fields).map(|()| Command::Other)
}

/// Commands one after the other from `at` on, and where that ended.
fn run(body: &[u8], mut at: usize) -> (Vec<Command>, usize) {
    let mut out = Vec::new();
    while at < body.len() {
        let mut r = Read::new(&body[at..]);
        match command(&mut r) {
            Some(found) => out.push(found),
            None => break,
        }
        at = body.len() - r.rest.len();
    }
    (out, at)
}

/// Every command of a frame that can be read, in order.
pub fn commands(frame: &[u8]) -> Vec<Command> {
    let Some(body) = frame.strip_prefix(&FRAME).and_then(|rest| Read::new(rest).blob()) else {
        return Vec::new();
    };
    let (mut out, mut at) = run(body, 0);
    while at < body.len() {
        // A run counts when it reaches the end of the frame, or is two commands or more and stops at what looks
        // like another command: one command alone can be an accident of the bytes.
        let next = (at + 4..body.len().saturating_sub(3)).filter(|&start| KINDS.iter().any(|kind| body[start..].starts_with(kind))).find_map(|start| {
            let (more, end) = run(body, start);
            (!more.is_empty() && (end == body.len() || more.len() > 1 && body[end] == 0x10)).then_some((more, end))
        });
        match next {
            Some((more, end)) => {
                out.extend(more);
                at = end;
            }
            None => break,
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gone(key: u64) -> Vec<u8> {
        let mut out = GONE.to_vec();
        out.signed(0).key(key).signed(0).unsigned(0);
        out
    }

    #[test]
    fn reading_goes_on_behind_a_command_nobody_knows() {
        let unknown = [0x10, 0x99, 0x00, 0x01, 1, 2, 3];
        let body = [gone(5), unknown.to_vec(), gone(6), gone(7)].concat();
        let mut frame = FRAME.to_vec();
        frame.blob(&body);
        let keys: Vec<u64> = commands(&frame).iter().filter_map(|command| if let Command::Gone(key) = command { Some(*key) } else { None }).collect();
        assert_eq!(keys, [5, 6, 7]);
    }
}
