//! Moving through a screen with a controller: directions step between buttons, A presses, held directions repeat.
use egui::{Event, Key, Modifiers};
use std::time::{Duration, Instant};

const FIRST_REPEAT: Duration = Duration::from_millis(380);
const NEXT_REPEAT: Duration = Duration::from_millis(110);

/// What matters of a controller for a menu. Sticks go from -1 to 1, up is positive.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Buttons {
    pub up: bool,
    pub down: bool,
    pub left: bool,
    pub right: bool,
    pub confirm: bool,
    pub back: bool,
    pub previous: bool,
    pub next: bool,
}

impl Buttons {
    /// Adds a stick to the directions.
    pub fn stick(mut self, x: f32, y: f32) -> Self {
        if x.abs().max(y.abs()) > 0.55 {
            let side = x.abs() > y.abs();
            self.left |= side && x < 0.0;
            self.right |= side && x > 0.0;
            self.down |= !side && y < 0.0;
            self.up |= !side && y > 0.0;
        }
        self
    }

    fn direction(&self) -> Option<Key> {
        [(self.up, Key::ArrowUp), (self.down, Key::ArrowDown), (self.left, Key::ArrowLeft), (self.right, Key::ArrowRight)]
            .into_iter().find_map(|(on, key)| on.then_some(key))
    }
}

/// Buttons that went down since the last frame.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Pressed {
    pub back: bool,
    pub previous: bool,
    pub next: bool,
}

#[derive(Default)]
pub struct Pad {
    before: Buttons,
    repeat_at: Option<Instant>,
}

impl Pad {
    /// Turns the state of the controller into key presses for the screen.
    pub fn step(&mut self, now: Buttons, at: Instant, events: &mut Vec<Event>) -> Pressed {
        let mut press = |key: Key| {
            for pressed in [true, false] {
                events.push(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE });
            }
        };
        match now.direction() {
            Some(key) if self.before.direction() != Some(key) => {
                press(key);
                self.repeat_at = Some(at + FIRST_REPEAT);
            }
            Some(key) if self.repeat_at.is_some_and(|t| at >= t) => {
                press(key);
                self.repeat_at = Some(at + NEXT_REPEAT);
            }
            Some(_) => {}
            None => self.repeat_at = None,
        }
        if now.confirm && !self.before.confirm {
            press(Key::Enter);
        }
        let new = Pressed {
            back: now.back && !self.before.back,
            previous: now.previous && !self.before.previous,
            next: now.next && !self.before.next,
        };
        self.before = now;
        new
    }

    /// Takes the buttons as they are, so one held while a screen opens doesn't press anything in it.
    pub fn ignore(&mut self, now: Buttons) {
        (self.before, self.repeat_at) = (now, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(events: &[Event]) -> Vec<Key> {
        events.iter().filter_map(|e| if let Event::Key { key, pressed: true, .. } = e { Some(*key) } else { None }).collect()
    }

    #[test]
    fn steps_once_then_repeats_while_held() {
        let (mut pad, start) = (Pad::default(), Instant::now());
        let down = Buttons::default().stick(0.1, -0.9);
        let mut count = |ms: u64, now: Buttons| {
            let mut events = Vec::new();
            pad.step(now, start + Duration::from_millis(ms), &mut events);
            keys(&events)
        };
        assert_eq!(count(0, down), [Key::ArrowDown]);
        assert_eq!(count(200, down), []);
        assert_eq!(count(400, down), [Key::ArrowDown]);
        assert_eq!(count(450, down), []);
        assert_eq!(count(600, Buttons::default()), []);
        assert_eq!(count(620, down), [Key::ArrowDown]);
    }

    #[test]
    fn a_button_held_from_before_presses_nothing() {
        let (mut pad, mut events) = (Pad::default(), Vec::new());
        let held = Buttons { confirm: true, back: true, ..Default::default() };
        pad.ignore(held);
        assert_eq!(pad.step(held, Instant::now(), &mut events), Pressed::default());
        assert!(events.is_empty());
    }
}
