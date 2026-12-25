//! Reads controllers for the launcher. How they move through a screen is in `look::pad`, shared with the in-game menu.
use crate::settings::Prompts;
use eframe::egui::{Context, Event, Key, Modifiers};
use gilrs::{Axis, Button, Gamepad, Gilrs};
use look::pad::{Buttons, Pad};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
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

/// What the rest of the launcher tells the thread that reads the controllers.
#[derive(Default)]
struct Wishes {
    /// The game is running, so it gets the controller.
    playing: AtomicBool,
    prompts: Mutex<Prompts>,
    /// The controller in use, for the settings page.
    name: Mutex<Option<String>>,
}

pub struct Controller {
    states: Receiver<State>,
    wishes: Arc<Wishes>,
    now: State,
    pad: Pad,
    used: bool,
    ctx: Context,
}

/// Where the launcher writes whose buttons the game should show: "ps5" for the controller in use, "ps5 always" if the
/// player picked them (crates/ingame/src/pad.rs).
pub fn file() -> Option<PathBuf> {
    Some(crate::settings::folder()?.join("pad"))
}

fn say(what: &str) {
    if let Some(file) = file() {
        let _ = std::fs::write(file, what);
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

/// Everything the game wants to know about one controller.
#[cfg(target_os = "linux")]
fn whole(g: &Gamepad) -> look::sony::State {
    const NAMES: [(Button, u16); 14] = [
        (Button::DPadUp, 0x0001), (Button::DPadDown, 0x0002), (Button::DPadLeft, 0x0004), (Button::DPadRight, 0x0008),
        (Button::Start, 0x0010), (Button::Select, 0x0020), (Button::LeftThumb, 0x0040), (Button::RightThumb, 0x0080),
        (Button::LeftTrigger, 0x0100), (Button::RightTrigger, 0x0200),
        (Button::South, 0x1000), (Button::East, 0x2000), (Button::West, 0x4000), (Button::North, 0x8000),
    ];
    let trigger = |b| g.button_data(b).map_or(0, |d| (d.value().clamp(0.0, 1.0) * 255.0).round() as u8);
    look::sony::State {
        buttons: NAMES.iter().filter(|(b, _)| g.is_pressed(*b)).fold(0, |all, (_, bit)| all | bit),
        triggers: [trigger(Button::LeftTrigger2), trigger(Button::RightTrigger2)],
        left: look::feed::stick(g.value(Axis::LeftStickX), g.value(Axis::LeftStickY)),
        right: look::feed::stick(g.value(Axis::RightStickX), g.value(Axis::RightStickY)),
    }
}

/// Gives the game the controller last used, and shakes it when the game says so.
#[cfg(target_os = "linux")]
struct Feeder {
    feed: &'static look::feed::Feed,
    active: Option<gilrs::GamepadId>,
    touchpad: Option<(gilrs::GamepadId, Option<crate::feed::Touchpad>)>,
    last: Option<look::sony::State>,
    beat: Instant,
    shaking: ([u16; 2], Option<gilrs::ff::Effect>),
}

#[cfg(target_os = "linux")]
impl Feeder {
    fn new() -> Option<Self> {
        let feed = crate::feed::open().ok()?;
        feed.write(None);
        Some(Self { feed, active: None, touchpad: None, last: None, beat: Instant::now(), shaking: ([0; 2], None) })
    }

    fn step(&mut self, gilrs: &mut Gilrs, playing: bool) {
        let state = |id| gilrs.connected_gamepad(id).map(|g| whole(&g));
        let touched = |s: &look::sony::State| *s != Default::default();
        let now = self.active.and_then(state);
        if !now.is_some_and(|s| touched(&s)) {
            let other = gilrs.gamepads().map(|(id, _)| id).find(|&id| state(id).is_some_and(|s| touched(&s)));
            self.active = other.or(now.and(self.active)).or_else(|| gilrs.gamepads().next().map(|(id, _)| id));
        }
        if !playing {
            self.touchpad = None;
        } else if self.touchpad.as_ref().map(|t| t.0) != self.active {
            self.touchpad = self.active.map(|id| (id, crate::feed::Touchpad::of(gilrs, id)));
        }
        let mut new = self.active.and_then(state);
        if let (Some(s), Some((_, Some(t)))) = (&mut new, &mut self.touchpad) {
            s.buttons |= if t.is_pressed() { 0x0020 } else { 0 };
        }
        if new != self.last {
            self.last = new;
            self.feed.write(new);
        }
        if self.beat.elapsed() >= look::feed::BEAT {
            self.beat = Instant::now();
            self.feed.alive();
        }
        let motors = if playing { self.feed.shaking() } else { [0; 2] };
        if motors != self.shaking.0 {
            self.shaking = (motors, self.active.filter(|_| motors != [0; 2]).and_then(|id| shake(gilrs, id, motors)));
        }
    }
}

/// Lasts until the effect is dropped.
#[cfg(target_os = "linux")]
fn shake(gilrs: &mut Gilrs, id: gilrs::GamepadId, [strong, weak]: [u16; 2]) -> Option<gilrs::ff::Effect> {
    use gilrs::ff::{BaseEffect, BaseEffectType, EffectBuilder, Repeat, Replay, Ticks};
    let part = |kind| BaseEffect { kind, scheduling: Replay { play_for: Ticks::from_ms(1000), ..Default::default() }, envelope: Default::default() };
    let effect = EffectBuilder::new()
        .add_effect(part(BaseEffectType::Strong { magnitude: strong }))
        .add_effect(part(BaseEffectType::Weak { magnitude: weak }))
        .repeat(Repeat::Infinitely).gamepads(&[id]).finish(gilrs).ok()?;
    effect.play().ok()?;
    Some(effect)
}

/// How long to wait for the controller before looking at anything else.
const PLAYING: Duration = Duration::from_millis(8);
const RESTING: Duration = Duration::from_millis(150);

fn follow(wishes: &Wishes, ctx: &Context, send: &std::sync::mpsc::Sender<State>) {
    let Ok(mut gilrs) = Gilrs::new() else { return };
    #[cfg(target_os = "linux")]
    let mut feeder = Feeder::new();
    let ids = |g: Gamepad| kind(g.vendor_id(), g.product_id());
    let mut touched = gilrs.gamepads().find_map(|(_, g)| ids(g)).unwrap_or("xbox");
    let (mut last, mut said, mut named) = (State::default(), String::new(), None);
    loop {
        let playing = wishes.playing.load(Relaxed);
        let mut event = gilrs.next_event_blocking(Some(if playing { PLAYING } else { RESTING }));
        while let Some(e) = event {
            touched = ids(gilrs.gamepad(e.id)).unwrap_or(touched);
            event = gilrs.next_event();
        }
        let text = match wishes.prompts.lock().map(|p| *p).unwrap_or_default() {
            Prompts::Automatic => touched.to_owned(),
            chosen => format!("{} always", chosen.name()),
        };
        if text != said {
            say(&text);
            said = text;
        }
        let name = gilrs.gamepads().next().map(|(_, g)| match ids(g) {
            Some("ps5") => "PS5 controller".to_owned(),
            Some("ps4") => "PS4 controller".to_owned(),
            _ => g.name().to_owned(),
        });
        if name != named {
            if let Ok(mut now) = wishes.name.lock() {
                now.clone_from(&name);
            }
            named = name;
            ctx.request_repaint();
        }
        #[cfg(target_os = "linux")]
        if let Some(f) = &mut feeder {
            f.step(&mut gilrs, playing);
        }
        let now = read(&gilrs);
        if now != last {
            last = now;
            if send.send(now).is_err() {
                return;
            }
            ctx.request_repaint();
        }
    }
}

impl Controller {
    pub fn new(ctx: &Context, prompts: Prompts) -> Self {
        let (send, states) = channel();
        let wishes = Arc::new(Wishes { prompts: Mutex::new(prompts), ..Default::default() });
        let (theirs, wake) = (wishes.clone(), ctx.clone());
        std::thread::spawn(move || follow(&theirs, &wake, &send));
        Self { states, wishes, now: State::default(), pad: Pad::default(), used: false, ctx: ctx.clone() }
    }

    /// While the game runs, the controller is the game's.
    pub fn playing(&self, on: bool) {
        self.wishes.playing.store(on, Relaxed);
    }

    /// Whose buttons the game shows. Also works while it runs.
    pub fn prompts(&self, prompts: Prompts) {
        if let Ok(mut now) = self.wishes.prompts.lock() {
            *now = prompts;
        }
    }

    /// The controller that is connected.
    pub fn name(&self) -> Option<String> {
        self.wishes.name.lock().ok()?.clone()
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
        let mut c = Controller { states, wishes: Arc::default(), now: State::default(), pad: Pad::default(), used: false, ctx: Context::default() };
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
