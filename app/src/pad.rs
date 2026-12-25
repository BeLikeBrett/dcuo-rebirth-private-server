//! Reads controllers for the launcher. How they move through a screen is in `look::pad`, shared with the in-game menu.
use eframe::egui::{Context, Event, Key, Modifiers};
use gilrs::{Axis, Button, Gamepad, Gilrs};
use look::pad::{Buttons, Pad};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// Buttons that went down since the last frame.
#[derive(Default, Debug, PartialEq)]
pub struct Pressed {
    pub back: bool,
    pub previous: bool,
    pub next: bool,
    pub start: bool,
}

type State = (Buttons, bool);

pub struct Controller {
    states: Receiver<State>,
    now: State,
    pad: Pad,
    used: bool,
    ctx: Context,
}

/// Where the launcher writes which controller was touched last. On Linux the game sees every one as an Xbox controller,
/// and this lets it show the right buttons (crates/ingame/src/pad.rs).
pub fn file() -> Option<PathBuf> {
    Some(crate::settings::folder()?.join("pad"))
}

fn say(kind: &str) {
    if let Some(file) = file() {
        let _ = std::fs::write(file, kind);
    }
}

const SONY: u16 = 0x054c;
/// Steam's stand-in for a controller it has taken over. It says nothing about the real one.
const STEAM: u16 = 0x28de;

fn kind(vendor: Option<u16>, product: Option<u16>) -> Option<&'static str> {
    match (vendor?, product) {
        (SONY, Some(product)) if look::sony::is_ps5(product) => Some("ps5"),
        (SONY, _) => Some("ps4"),
        (STEAM, _) => None,
        _ => Some("xbox"),
    }
}

/// All connected controllers taken together.
fn read(gilrs: &Gilrs) -> State {
    let mut now = State::default();
    for (_, g) in gilrs.gamepads() {
        let b = &mut now.0;
        b.up |= g.is_pressed(Button::DPadUp);
        b.down |= g.is_pressed(Button::DPadDown);
        b.left |= g.is_pressed(Button::DPadLeft);
        b.right |= g.is_pressed(Button::DPadRight);
        b.confirm |= g.is_pressed(Button::South);
        b.back |= g.is_pressed(Button::East);
        b.previous |= g.is_pressed(Button::LeftTrigger);
        b.next |= g.is_pressed(Button::RightTrigger);
        *b = b.stick(g.value(Axis::LeftStickX), g.value(Axis::LeftStickY));
        now.1 |= g.is_pressed(Button::Start);
    }
    now
}

impl Controller {
    pub fn new(ctx: &Context) -> Self {
        let (send, states) = channel();
        let wake = ctx.clone();
        std::thread::spawn(move || {
            let Ok(mut gilrs) = Gilrs::new() else { return };
            let ids = |g: Gamepad| kind(g.vendor_id(), g.product_id());
            let mut touched = gilrs.gamepads().find_map(|(_, g)| ids(g)).unwrap_or("xbox");
            say(touched);
            let mut last = State::default();
            loop {
                let event = gilrs.next_event_blocking(None);
                if let Some(kind) = event.and_then(|e| ids(gilrs.gamepad(e.id))).filter(|&k| k != touched) {
                    touched = kind;
                    say(kind);
                }
                let now = read(&gilrs);
                if now != last {
                    last = now;
                    if send.send(now).is_err() {
                        return;
                    }
                    wake.request_repaint();
                }
            }
        });
        Self { states, now: State::default(), pad: Pad::default(), used: false, ctx: ctx.clone() }
    }

    /// Turns what happened since the last frame into key presses. When not `listening`, it is all ignored.
    pub fn step(&mut self, listening: bool, events: &mut Vec<Event>) -> Pressed {
        let mut out = Pressed::default();
        loop {
            let (new, more) = match self.states.try_recv() {
                Ok(state) => (state, true),
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => (self.now, false),
            };
            let start = new.1 && !self.now.1;
            self.now = new;
            if listening {
                let before = events.len();
                let p = self.pad.step(new.0, Instant::now(), events);
                out = Pressed { back: out.back | p.back, previous: out.previous | p.previous, next: out.next | p.next, start: out.start | start };
                self.used |= events.len() > before || out != Pressed::default();
            } else {
                self.pad.ignore(new.0);
            }
            if !more {
                break;
            }
        }
        if events.iter().any(|e| matches!(e, Event::PointerMoved(_))) {
            self.used = false;
        }
        if listening && is_held(&self.now.0) {
            self.ctx.request_repaint_after(Duration::from_millis(30)); // for repeating
        }
        out
    }

    /// Whether a controller was used after the mouse.
    pub fn in_use(&self) -> bool {
        self.used
    }
}

fn is_held(b: &Buttons) -> bool {
    b.up || b.down || b.left || b.right
}

pub fn key(key: Key) -> Event {
    Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

pub fn is_direction(event: &Event) -> bool {
    matches!(event, Event::Key { key: Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight, .. })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_controllers_apart() {
        assert_eq!(kind(Some(SONY), Some(0x0ce6)), Some("ps5"));
        assert_eq!(kind(Some(SONY), Some(0x09cc)), Some("ps4"));
        assert_eq!(kind(Some(0x045e), Some(0x0b12)), Some("xbox"));
        assert_eq!(kind(Some(STEAM), Some(0x11ff)), None);
    }

    #[test]
    fn a_quick_press_counts_and_an_ignored_one_does_not() {
        let (send, states) = channel();
        let mut c = Controller { states, now: State::default(), pad: Pad::default(), used: false, ctx: Context::default() };
        let press = |b: Buttons, start: bool| [(b, start), State::default()].map(|s| send.send(s).unwrap());
        let mut events = Vec::new();

        // Down and up again between two frames.
        press(Buttons { confirm: true, next: true, ..Default::default() }, true);
        assert_eq!(c.step(true, &mut events), Pressed { next: true, start: true, ..Default::default() });
        assert_eq!(events.len(), 2, "A pressed and let go");
        assert!(c.in_use());

        // In the game: nothing, and a button still held when it closes doesn't count either.
        events.clear();
        press(Buttons { down: true, ..Default::default() }, true);
        send.send((Buttons { confirm: true, back: true, ..Default::default() }, true)).unwrap();
        assert_eq!(c.step(false, &mut events), Pressed::default());
        assert_eq!(c.step(true, &mut events), Pressed::default());
        assert!(events.is_empty());
    }
}
