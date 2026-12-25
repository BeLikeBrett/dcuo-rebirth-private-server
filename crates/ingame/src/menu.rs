//! The developer menu: F9, or both sticks pressed in. Go anywhere, change the character, start a scene over.
use crate::draw::Painter;
use crate::hooks::{free_cursor, OPEN, WINDOW};
use crate::link::Link;
use crate::pad;
use egui::{pos2, vec2, Align2, Color32, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, ScrollArea, Shape, Stroke, Ui, UiBuilder, ViewportId};
use look::pad::{Buttons, Pad};
use look::*;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::Graphics::Direct3D9::{IDirect3DDevice9, D3DSURFACE_DESC, D3DBACKBUFFER_TYPE_MONO};
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Input::XboxController::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetForegroundWindow, WM_KEYDOWN};

const SIZE: egui::Vec2 = vec2(490.0, 560.0);
/// How often the menu asks where the player is while it is open.
const ASK: Duration = Duration::from_millis(700);
const TABS: [&str; 3] = ["Go To", "Character", "Mission"];

/// After the menu closes the game gets no controller until everything is let go, or B would also dodge.
pub static HOLD: AtomicBool = AtomicBool::new(false);
/// What the window and the mouse did since the last picture.
static WAITING: Mutex<Waiting> = Mutex::new(Waiting { events: Vec::new(), moved: (0, 0) });
static MENU: Mutex<Option<Menu>> = Mutex::new(None);

struct Waiting {
    events: Vec<Event>,
    moved: (i32, i32),
}

pub fn toggle() {
    let open = !OPEN.load(Relaxed);
    HOLD.store(!open, Relaxed);
    OPEN.store(open, Relaxed);
}

/// A key pressed while the menu is open.
pub fn key(message: u32, code: usize) {
    if message != WM_KEYDOWN {
        return;
    }
    let key = match code as u16 {
        VK_ESCAPE => return toggle(),
        VK_UP => Key::ArrowUp,
        VK_DOWN => Key::ArrowDown,
        VK_LEFT => Key::ArrowLeft,
        VK_RIGHT => Key::ArrowRight,
        VK_TAB => Key::Tab,
        VK_RETURN => Key::Enter,
        _ => return,
    };
    if let Ok(mut waiting) = WAITING.lock() {
        waiting.events.extend([true, false].map(|pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }));
    }
}

pub fn scroll(notches: f32) {
    if let Ok(mut waiting) = WAITING.lock() {
        waiting.events.push(Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta: vec2(0.0, notches), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: Modifiers::NONE });
    }
}

/// Mouse movement the game was told about while the pointer itself stood still.
pub fn moved(x: i32, y: i32) {
    if let Ok(mut waiting) = WAITING.lock() {
        waiting.moved.0 += x;
        waiting.moved.1 += y;
    }
}

fn buttons(g: &XINPUT_GAMEPAD) -> Buttons {
    let on = |bit: u16| g.wButtons & bit != 0;
    Buttons {
        up: on(XINPUT_GAMEPAD_DPAD_UP), down: on(XINPUT_GAMEPAD_DPAD_DOWN), left: on(XINPUT_GAMEPAD_DPAD_LEFT), right: on(XINPUT_GAMEPAD_DPAD_RIGHT),
        confirm: on(XINPUT_GAMEPAD_A), back: on(XINPUT_GAMEPAD_B), previous: on(XINPUT_GAMEPAD_LEFT_SHOULDER), next: on(XINPUT_GAMEPAD_RIGHT_SHOULDER),
    }.stick(g.sThumbLX as f32 / 32768.0, g.sThumbLY as f32 / 32768.0)
}

struct Menu {
    ctx: egui::Context,
    painter: Painter,
    link: Link,
    start: Instant,
    pad: Pad,
    sticks: bool,
    was_open: bool,
    mouse: Pos2,
    system_mouse: (i32, i32),
    clicked: bool,
    asked: Option<Instant>,
    tab: usize,
    level: i64,
}

// Only ever used behind the lock, from whichever thread shows the game's picture.
unsafe impl Send for Menu {}

/// Runs before every picture the game shows.
pub unsafe fn frame(device: &IDirect3DDevice9) {
    let Ok(mut menu) = MENU.lock() else { return };
    let menu = menu.get_or_insert_with(|| {
        let ctx = egui::Context::default();
        apply(&ctx);
        Menu {
            ctx, painter: Painter::default(), link: Link::new(std::env::var("DCUO_MENU").unwrap_or_default()), start: Instant::now(), pad: Pad::default(),
            sticks: false, was_open: false, mouse: pos2(200.0, 200.0), system_mouse: (0, 0), clicked: false, asked: None, tab: 0, level: 0,
        }
    });
    menu.frame(device);
}

impl Menu {
    unsafe fn frame(&mut self, device: &IDirect3DDevice9) {
        let pad = pad::read().map(|s| s.Gamepad);
        let both = XINPUT_GAMEPAD_LEFT_THUMB | XINPUT_GAMEPAD_RIGHT_THUMB;
        let sticks = pad.is_some_and(|g| g.wButtons & both == both);
        if sticks && !self.sticks {
            toggle();
        }
        self.sticks = sticks;
        let now = pad.as_ref().map(buttons).unwrap_or_default();
        let open = OPEN.load(Relaxed);
        if open && !self.was_open {
            (self.level, self.asked) = (0, None);
            self.pad.ignore(now);
            free_cursor();
            if let Ok(mut waiting) = WAITING.lock() {
                (waiting.events, waiting.moved) = (Vec::new(), (0, 0));
            }
        }
        self.was_open = open;
        if !open {
            return;
        }
        let mut size = D3DSURFACE_DESC::default();
        if device.GetBackBuffer(0, 0, D3DBACKBUFFER_TYPE_MONO).and_then(|b| b.GetDesc(&mut size)).is_err() || size.Height == 0 {
            return;
        }
        let scale = (size.Height as f32 / 860.0).max(0.8);
        let screen = vec2(size.Width as f32, size.Height as f32) / scale;
        let mut events = self.pointer(scale, screen);
        let pressed = self.pad.step(now, Instant::now(), &mut events);
        // With nothing picked yet, the first direction picks the first button.
        if self.ctx.memory(|m| m.focused()).is_none() {
            for event in &mut events {
                if let Event::Key { key, .. } = event {
                    if matches!(key, Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight) {
                        *key = Key::Tab;
                    }
                }
            }
        }
        if pressed.back {
            return toggle();
        }
        self.tab = (self.tab + TABS.len() + pressed.next as usize - pressed.previous as usize) % TABS.len();
        if self.asked.is_none_or(|t| t.elapsed() > ASK) {
            self.asked = Some(Instant::now());
            self.link.send(json!({"do": "state"}));
        }

        let mut input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, screen)), time: Some(self.start.elapsed().as_secs_f64()), events, focused: true, ..Default::default() };
        input.viewports.entry(ViewportId::ROOT).or_default().native_pixels_per_point = Some(scale);
        let ctx = self.ctx.clone();
        let out = ctx.run_ui(input, |ui| self.show(ui));
        let shapes = ctx.tessellate(out.shapes, out.pixels_per_point);
        if self.painter.textures(device, &out.textures_delta).is_ok() {
            let _ = self.painter.paint(device, &shapes, out.pixels_per_point);
        }
        self.painter.free(&out.textures_delta);
    }

    /// Where the pointer is and whether it clicks. Follows the system's pointer, or the movement if the game holds that still.
    unsafe fn pointer(&mut self, scale: f32, screen: egui::Vec2) -> Vec<Event> {
        let (mut events, moved) = match WAITING.lock() {
            Ok(mut w) => (std::mem::take(&mut w.events), std::mem::take(&mut w.moved)),
            Err(_) => Default::default(),
        };
        let window = WINDOW.load(Relaxed) as *mut core::ffi::c_void;
        let mut at = POINT { x: 0, y: 0 };
        GetCursorPos(&mut at);
        ScreenToClient(window, &mut at);
        if (at.x, at.y) != self.system_mouse {
            self.system_mouse = (at.x, at.y);
            self.mouse = pos2(at.x as f32, at.y as f32) / scale;
        } else {
            self.mouse += vec2(moved.0 as f32, moved.1 as f32) / scale;
        }
        self.mouse = self.mouse.clamp(Pos2::ZERO, screen.to_pos2());
        events.push(Event::PointerMoved(self.mouse));
        let clicked = GetForegroundWindow() == window && GetAsyncKeyState(VK_LBUTTON as i32) < 0;
        if clicked != self.clicked {
            self.clicked = clicked;
            events.push(Event::PointerButton { pos: self.mouse, button: PointerButton::Primary, pressed: clicked, modifiers: Modifiers::NONE });
        }
        events
    }

    /// Sends a command. Ones that open a map also close the menu.
    fn run(&mut self, command: Value, close: bool) {
        self.link.send(command);
        self.asked = Some(Instant::now());
        if close {
            toggle();
        }
    }

    fn show(&mut self, ui: &mut Ui) {
        let all = ui.max_rect();
        let place = Rect::from_min_size(pos2(all.left() + 40.0, (all.center().y - SIZE.y / 2.0).max(10.0)), SIZE);
        let room = window(ui.painter(), place, "Developer Menu");
        ui.scope_builder(UiBuilder::new().max_rect(room), |ui| self.inside(ui));
        // The game hides the system's pointer, so the menu brings its own.
        let p = self.mouse;
        let arrow = [p, p + vec2(0.0, 17.0), p + vec2(4.5, 13.0), p + vec2(12.0, 12.0)];
        let top = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("pointer")));
        top.add(Shape::convex_polygon(vec![arrow[0], arrow[1], arrow[2]], Color32::WHITE, Stroke::NONE));
        top.add(Shape::convex_polygon(vec![arrow[0], arrow[2], arrow[3]], Color32::WHITE, Stroke::NONE));
        top.add(Shape::closed_line(arrow.to_vec(), Stroke::new(1.2, VOID)));
    }

    fn inside(&mut self, ui: &mut Ui) {
        let (state, connected) = self.link.shared.lock().map(|s| (s.state.clone(), s.connected)).unwrap_or_default();
        ui.horizontal(|ui| {
            for (i, name) in TABS.iter().enumerate() {
                if tab(ui, name, self.tab == i, None) {
                    self.tab = i;
                }
            }
        });
        ui.add_space(6.0);
        let bottom = ui.max_rect().bottom();
        match &state {
            Some(state) if connected => {
                // The server keeps the character as it was before the first change here, so there is always a way back.
                if state["testing"].as_bool().unwrap_or(false) {
                    ui.horizontal(|ui| {
                        let width = ui.available_width() - 150.0;
                        ui.allocate_ui(vec2(width, 30.0), |ui| ui.label(egui::RichText::new("You changed this character. Your real one is saved.").size(12.5).color(AMBER)));
                        if small_button(ui, "Back to Normal", ui.available_width(), true, PICKED) {
                            self.level = 0;
                            self.run(json!({"do": "normal"}), true);
                        }
                    });
                    ui.add_space(4.0);
                }
                let height = bottom - ui.cursor().top() - 44.0;
                ScrollArea::vertical().id_salt(self.tab).max_height(height).auto_shrink(false).show(ui, |ui| match self.tab {
                    0 => self.go_to(ui, state),
                    1 => self.character(ui, state),
                    _ => self.mission(ui, state),
                });
                if let Some(error) = state["error"].as_str() {
                    ui.painter().text(pos2(ui.max_rect().left(), bottom - 26.0), Align2::LEFT_CENTER, format!("Didn't work: {error}"), egui::FontId::proportional(12.5), AMBER);
                }
            }
            _ => {
                ui.label("Waiting for the server. The menu works once your character is in the world.");
            }
        }
        let hint = match crate::pad::kind() {
            Some(crate::prompts::Kind::Ps4 | crate::prompts::Kind::Ps5) => "F9 or L3 + R3 closes this. L1 / R1 switches tabs.",
            _ => "F9 or both sticks pressed closes this. LB / RB switches tabs.",
        };
        ui.painter().text(pos2(ui.max_rect().left(), bottom - 8.0), Align2::LEFT_CENTER, hint, egui::FontId::proportional(12.0), MUTED);
    }

    fn go_to(&mut self, ui: &mut Ui, state: &Value) {
        heading(ui, "Zones");
        for place in state["places"].as_array().into_iter().flatten() {
            if let (Some(key), Some(title)) = (place[0].as_str(), place[1].as_str()) {
                if small_button(ui, title, ui.available_width(), true, TEAL) {
                    self.run(json!({"do": "warp", "place": key}), true);
                }
            }
        }
        ui.add_space(8.0);
        heading(ui, "Your spots");
        let spots: Vec<&str> = state["spots"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        for spot in &spots {
            ui.horizontal(|ui| {
                let width = ui.available_width() - 88.0;
                if small_button(ui, spot, width, true, TEAL) {
                    self.run(json!({"do": "goto", "spot": spot}), true);
                }
                if small_button(ui, "Remove", 80.0, true, DANGER) {
                    self.run(json!({"do": "forget", "spot": spot}), false);
                }
            });
        }
        if small_button(ui, "Save Where I'm Standing", ui.available_width(), true, PICKED) {
            let map = state["map_title"].as_str().unwrap_or("Spot");
            let name = (1..).map(|n| format!("{map} {n}")).find(|n| !spots.contains(&n.as_str())).unwrap_or_default();
            self.run(json!({"do": "save", "spot": name}), false);
        }
        if let Some([x, y, z]) = state["at"].as_array().map(Vec::as_slice) {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(format!("{}   {x}, {y}, {z}", state["map"].as_str().unwrap_or(""))).size(11.5).color(MUTED));
        }
    }

    fn character(&mut self, ui: &mut Ui, state: &Value) {
        let level = state["level"].as_i64().unwrap_or(1);
        heading(ui, &format!("{}, level {level} {}", state["name"].as_str().unwrap_or(""), state["power_name"].as_str().unwrap_or("")));
        ui.label(format!("Health {} / {}     Power {} / {}", state["health"][0], state["health"][1], state["power"][0], state["power"][1]));
        ui.add_space(4.0);
        for (key, name, note) in [("god", "God Mode", "Your health stays full."), ("power", "Endless Power", "Your power bar stays full."),
                                  ("cooldowns", "No Cooldowns", "Every ability is ready again right away.")] {
            let on = state["on"][key].as_bool().unwrap_or(false);
            if switch(ui, name, note, on) {
                self.run(json!({"do": key, "on": !on}), false);
            }
        }
        if small_button(ui, "Refill Health and Power", ui.available_width(), true, TEAL) {
            self.run(json!({"do": "heal"}), false);
        }
        ui.add_space(8.0);
        heading(ui, "Level");
        let wanted = if self.level == 0 { level } else { self.level };
        ui.horizontal(|ui| {
            for (label, step) in [("-5", -5), ("-1", -1), ("+1", 1), ("+5", 5)] {
                if small_button(ui, label, 48.0, true, TEAL) {
                    self.level = (wanted + step).clamp(1, 30);
                }
            }
            if small_button(ui, &format!("Set to {wanted}"), ui.available_width(), wanted != level, PICKED) {
                self.run(json!({"do": "level", "to": wanted}), false);
                self.level = 0;
            }
        });
    }

    fn mission(&mut self, ui: &mut Ui, state: &Value) {
        let (Some(step), steps) = (state["step"].as_i64(), state["steps"].as_i64().unwrap_or(0)) else {
            ui.label("Nothing here has steps yet. Brainiac's ship and Gorilla Grodd's Lab do.");
            return;
        };
        heading(ui, state["map_title"].as_str().unwrap_or("Mission"));
        ui.label(format!("You're on step {} of {steps}. Enemies from earlier steps are gone when you jump ahead.", step + 1));
        ui.add_space(4.0);
        if small_button(ui, "Start Over", ui.available_width(), true, PICKED) {
            self.run(json!({"do": "scene", "step": 0}), true);
        }
        ui.horizontal(|ui| {
            let half = (ui.available_width() - 8.0) / 2.0;
            if small_button(ui, "Back One Step", half, step > 0, TEAL) {
                self.run(json!({"do": "scene", "step": step - 1}), true);
            }
            if small_button(ui, "Skip This Step", half, step + 1 < steps, TEAL) {
                self.run(json!({"do": "scene", "step": step + 1}), true);
            }
        });
        ui.add_space(8.0);
        heading(ui, "Jump to a step");
        ui.horizontal_wrapped(|ui| {
            for i in 0..steps {
                if small_button(ui, &format!("{}", i + 1), 44.0, true, if i == step { PICKED } else { TEAL }) {
                    self.run(json!({"do": "scene", "step": i}), true);
                }
            }
        });
    }
}
