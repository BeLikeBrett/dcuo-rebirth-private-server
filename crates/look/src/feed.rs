//! The controller, handed straight from the launcher to the game through a small shared file (Linux).
//!
//! The launcher reads the controller from the system itself. Neither Steam nor Wine has to know it, so it doesn't matter
//! how either is set up. The game's side sends back how strongly the controller should shake.
use crate::sony::State;
use std::sync::atomic::{fence, AtomicU32, Ordering::{Acquire, Relaxed, Release}};

pub const SIZE: usize = std::mem::size_of::<Feed>();
/// The launcher says it is still there this often. The game stops believing the file after `SILENT` without that.
pub const BEAT: std::time::Duration = std::time::Duration::from_millis(200);
pub const SILENT: std::time::Duration = std::time::Duration::from_millis(1500);
const MARK: u32 = 0x4443_5031;

/// All zeros is a valid one that says nothing yet.
#[repr(C)]
pub struct Feed {
    mark: AtomicU32,
    /// Odd while the launcher is writing.
    turn: AtomicU32,
    beat: AtomicU32,
    connected: AtomicU32,
    buttons: AtomicU32,
    left: AtomicU32,
    right: AtomicU32,
    shake: AtomicU32,
}

fn pair([a, b]: [i16; 2]) -> u32 {
    u32::from(a as u16) | u32::from(b as u16) << 16
}

fn unpair(v: u32) -> [i16; 2] {
    [v as u16 as i16, (v >> 16) as u16 as i16]
}

impl Feed {
    /// For the launcher, the only writer. None: no controller.
    pub fn write(&self, state: Option<State>) {
        let s = state.unwrap_or_default();
        let turn = self.turn.load(Relaxed);
        self.turn.store(turn.wrapping_add(1), Relaxed);
        fence(Release);
        self.connected.store(state.is_some() as u32, Relaxed);
        self.buttons.store(u32::from(s.buttons) | u32::from(s.triggers[0]) << 16 | u32::from(s.triggers[1]) << 24, Relaxed);
        self.left.store(pair(s.left), Relaxed);
        self.right.store(pair(s.right), Relaxed);
        self.turn.store(turn.wrapping_add(2), Release);
        self.mark.store(MARK, Release);
    }

    pub fn alive(&self) {
        self.beat.fetch_add(1, Relaxed);
    }

    pub fn beat(&self) -> Option<u32> {
        (self.mark.load(Acquire) == MARK).then(|| self.beat.load(Relaxed))
    }

    /// For the game.
    pub fn read(&self) -> Option<State> {
        for _ in 0..1000 {
            let turn = self.turn.load(Acquire);
            let (on, b, l, r) = (self.connected.load(Relaxed), self.buttons.load(Relaxed), self.left.load(Relaxed), self.right.load(Relaxed));
            fence(Acquire);
            if turn & 1 == 0 && self.turn.load(Relaxed) == turn {
                return (on != 0).then_some(State { buttons: b as u16, triggers: [(b >> 16) as u8, (b >> 24) as u8], left: unpair(l), right: unpair(r) });
            }
            std::hint::spin_loop();
        }
        None
    }

    /// Strong and weak motor, 0 to 65535.
    pub fn shake(&self, motors: [u16; 2]) {
        self.shake.store(u32::from(motors[0]) | u32::from(motors[1]) << 16, Relaxed);
    }

    pub fn shaking(&self) -> [u16; 2] {
        let v = self.shake.load(Relaxed);
        [v as u16, (v >> 16) as u16]
    }
}

/// A stick from -1 to 1 without its wobble in the middle, and all the way out a little before its edge. Both
/// directions count together, so slow turns stay round.
pub fn stick(x: f32, y: f32) -> [i16; 2] {
    const INNER: f32 = 0.10;
    const OUTER: f32 = 0.96;
    let far = x.hypot(y);
    if far <= INNER {
        return [0, 0];
    }
    let scale = ((far - INNER) / (OUTER - INNER)).min(1.0) / far * 32767.0;
    [x, y].map(|v| (v * scale).round().clamp(-32767.0, 32767.0) as i16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrives_as_it_was_sent() {
        let feed: Feed = unsafe { std::mem::zeroed() };
        assert_eq!((feed.beat(), feed.read()), (None, None));
        let s = State { buttons: 0x9001, triggers: [3, 255], left: [-32767, 5], right: [1, -1] };
        feed.write(Some(s));
        assert_eq!((feed.beat(), feed.read()), (Some(0), Some(s)));
        feed.shake([65535, 7]);
        assert_eq!(feed.shaking(), [65535, 7]);
        feed.write(None);
        assert_eq!(feed.read(), None);
    }

    /// Never a mix of two states, however the two sides overlap.
    #[test]
    fn never_half_written() {
        let feed: Feed = unsafe { std::mem::zeroed() };
        std::thread::scope(|t| {
            t.spawn(|| (0..200_000u32).for_each(|i| {
                let v = i as i16;
                feed.write(Some(State { buttons: i as u16, triggers: [i as u8; 2], left: [v, v], right: [v, v] }));
            }));
            for _ in 0..200_000 {
                if let Some(s) = feed.read() {
                    assert!(s.left == [s.buttons as i16; 2] && s.right == s.left && s.triggers == [s.buttons as u8; 2]);
                }
            }
        });
    }

    #[test]
    fn sticks_rest_and_reach_the_edge() {
        assert_eq!(stick(0.035, -0.06), [0, 0], "a worn DualSense at rest");
        assert_eq!(stick(1.0, 0.0), [32767, 0]);
        assert_eq!(stick(0.0, -0.97), [0, -32767]);
        let [x, y] = stick(0.3, 0.3);
        assert!(x == y && x > 3000 && x < 9000);
    }
}
