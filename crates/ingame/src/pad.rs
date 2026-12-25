//! One controller for the game, whichever one the player picks up.
//!
//! The game only listens to the first controller. Steam often fills that place with a virtual one that never moves,
//! so the real controller comes second and does nothing. Here the game always gets the controller last used.
use crate::{hooks::OPEN, menu::HOLD, prompts::Kind, sony};
use std::sync::{atomic::Ordering::Relaxed, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows_sys::core::{BOOL, PCSTR};
use windows_sys::Win32::Foundation::{ERROR_DEVICE_NOT_CONNECTED, ERROR_SUCCESS};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::Win32::UI::Input::XboxController::{XINPUT_CAPABILITIES, XINPUT_DEVSUBTYPE_GAMEPAD, XINPUT_DEVTYPE_GAMEPAD, XINPUT_GAMEPAD, XINPUT_STATE, XINPUT_VIBRATION};

const SLOTS: usize = 4;
/// The place after those is a PlayStation controller we read ourselves.
const SONY: usize = SLOTS;
/// Looking for a controller in an empty place is slow on Windows, so it is done rarely.
const LOOK_AGAIN: Duration = Duration::from_secs(2);
/// How long the controller in use has to rest before another one can take over.
const REST: Duration = Duration::from_millis(400);

type GetState = unsafe extern "system" fn(u32, *mut XINPUT_STATE) -> u32;
type SetState = unsafe extern "system" fn(u32, *const XINPUT_VIBRATION) -> u32;
type GetCapabilities = unsafe extern "system" fn(u32, u32, *mut XINPUT_CAPABILITIES) -> u32;
type Enable = unsafe extern "system" fn(BOOL);

struct Real {
    state: GetState,
    vibrate: SetState,
    capabilities: GetCapabilities,
    enable: Option<Enable>,
}

/// The system's own controller library.
fn real() -> Option<&'static Real> {
    static REAL: OnceLock<Option<Real>> = OnceLock::new();
    REAL.get_or_init(|| unsafe {
        let mut folder = [0u16; 260];
        let n = GetSystemDirectoryW(folder.as_mut_ptr(), folder.len() as u32) as usize;
        let replaced = std::env::var("DCUO_XINPUT").ok();       // another library to read from, for tests
        ["xinput1_4.dll", "xinput1_3.dll", "xinput9_1_0.dll"].iter().find_map(|name| {
            let path = replaced.clone().unwrap_or_else(|| format!("{}\\{name}", String::from_utf16_lossy(&folder[..n])));
            let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
            let library = LoadLibraryW(wide.as_ptr());
            if library.is_null() {
                return None;
            }
            let get = |name: PCSTR| GetProcAddress(library, name);
            Some(Real {
                state: std::mem::transmute::<unsafe extern "system" fn() -> isize, GetState>(get(c"XInputGetState".as_ptr().cast())?),
                vibrate: std::mem::transmute::<unsafe extern "system" fn() -> isize, SetState>(get(c"XInputSetState".as_ptr().cast())?),
                capabilities: std::mem::transmute::<unsafe extern "system" fn() -> isize, GetCapabilities>(get(c"XInputGetCapabilities".as_ptr().cast())?),
                enable: get(c"XInputEnable".as_ptr().cast()).map(|f| std::mem::transmute::<unsafe extern "system" fn() -> isize, Enable>(f)),
            })
        })
    }).as_ref()
}

struct Pads {
    looked: [Option<Instant>; SLOTS],
    present: [bool; SLOTS],
    active: Option<usize>,
    used: Instant,
    packet: u32,
    last: XINPUT_GAMEPAD,
}

static PADS: Mutex<Option<Pads>> = Mutex::new(None);

/// Whether somebody is touching it. Sticks at rest are never quite still.
fn touched(g: &XINPUT_GAMEPAD) -> bool {
    let far = |v: i16| v.unsigned_abs() > 9000;
    g.wButtons != 0 || g.bLeftTrigger > 40 || g.bRightTrigger > 40 || far(g.sThumbLX) || far(g.sThumbLY) || far(g.sThumbRX) || far(g.sThumbRY)
}

fn same(a: &XINPUT_GAMEPAD, b: &XINPUT_GAMEPAD) -> bool {
    (a.wButtons, a.bLeftTrigger, a.bRightTrigger, a.sThumbLX, a.sThumbLY, a.sThumbRX, a.sThumbRY)
        == (b.wButtons, b.bLeftTrigger, b.bRightTrigger, b.sThumbLX, b.sThumbLY, b.sThumbRX, b.sThumbRY)
}

impl Pads {
    fn new() -> Self {
        Self { looked: [None; SLOTS], present: [false; SLOTS], active: None, used: Instant::now(), packet: 0, last: unsafe { std::mem::zeroed() } }
    }

    fn read(&mut self, real: &Real) -> Option<XINPUT_STATE> {
        let now = Instant::now();
        let mut states = [None; SLOTS + 1];
        states[SONY] = sony::state().map(|pad| XINPUT_STATE { dwPacketNumber: 0, Gamepad: pad });
        for (i, state) in states.iter_mut().enumerate().take(SLOTS) {
            if !self.present[i] && self.looked[i].is_some_and(|t| now - t < LOOK_AGAIN) {
                continue;
            }
            self.looked[i] = Some(now);
            let mut s: XINPUT_STATE = unsafe { std::mem::zeroed() };
            self.present[i] = unsafe { (real.state)(i as u32, &mut s) } == ERROR_SUCCESS;
            *state = self.present[i].then_some(s);
        }
        let in_use = self.active.and_then(|i| states[i]);
        if in_use.is_some_and(|s| touched(&s.Gamepad)) {
            self.used = now;
        } else if in_use.is_none() || now - self.used > REST {
            if let Some(i) = (0..=SONY).find(|&i| states[i].is_some_and(|s| touched(&s.Gamepad))) {
                (self.active, self.used) = (Some(i), now);
            } else if in_use.is_none() {
                self.active = (0..=SONY).find(|&i| states[i].is_some());
            }
        }
        let mut state = states[self.active?]?;
        // The game takes a new number as "something changed", and controllers count separately.
        if !same(&state.Gamepad, &self.last) {
            (self.packet, self.last) = (self.packet.wrapping_add(1), state.Gamepad);
        }
        state.dwPacketNumber = self.packet;
        Some(state)
    }
}

pub fn read() -> Option<XINPUT_STATE> {
    let real = real()?;
    PADS.lock().ok()?.get_or_insert_with(Pads::new).read(real)
}

pub fn connected() -> bool {
    active().is_some()
}

/// Which buttons it has. On Linux every controller arrives here as an Xbox one, so the launcher writes down what it
/// really is.
pub fn kind() -> Kind {
    static SAID: Mutex<Option<(Instant, Kind)>> = Mutex::new(None);
    if active() == Some(SONY as u32) {
        return sony::kind();
    }
    let Ok(mut said) = SAID.lock() else { return Kind::Xbox };
    match *said {
        Some((at, kind)) if at.elapsed() < Duration::from_secs(1) => kind,
        _ => {
            let text = std::env::var_os("DCUO_PAD").and_then(|file| std::fs::read_to_string(file).ok());
            let kind = match text.as_deref().map(str::trim) {
                Some("ps4") => Kind::Ps4,
                Some("ps5") => Kind::Ps5,
                _ => Kind::Xbox,
            };
            *said = Some((Instant::now(), kind));
            kind
        }
    }
}

fn active() -> Option<u32> {
    PADS.lock().ok()?.as_ref()?.active.map(|i| i as u32)
}

/// # Safety
/// Called by the game with a valid pointer, as documented for XInput.
#[no_mangle]
pub unsafe extern "system" fn XInputGetState(user: u32, out: *mut XINPUT_STATE) -> u32 {
    match (user, read()) {
        (0, Some(mut state)) if !out.is_null() => {
            if state.Gamepad.wButtons == 0 {
                HOLD.store(false, Relaxed);
            }
            if OPEN.load(Relaxed) || HOLD.load(Relaxed) {       // the developer menu has the controller
                state = std::mem::zeroed();
            }
            *out = state;
            ERROR_SUCCESS
        }
        _ => ERROR_DEVICE_NOT_CONNECTED,
    }
}

/// # Safety
/// Called by the game with a valid pointer, as documented for XInput.
#[no_mangle]
pub unsafe extern "system" fn XInputSetState(user: u32, vibration: *const XINPUT_VIBRATION) -> u32 {
    match (user, real(), active()) {
        (0, _, Some(pad)) if pad == SONY as u32 => ERROR_SUCCESS,        // no rumble for these yet
        (0, Some(real), Some(pad)) if !vibration.is_null() => (real.vibrate)(pad, vibration),
        _ => ERROR_DEVICE_NOT_CONNECTED,
    }
}

/// # Safety
/// Called by the game with a valid pointer, as documented for XInput.
#[no_mangle]
pub unsafe extern "system" fn XInputGetCapabilities(user: u32, flags: u32, out: *mut XINPUT_CAPABILITIES) -> u32 {
    if user == 0 && active().is_none() {
        read();
    }
    match (user, real(), active()) {
        (0, _, Some(pad)) if pad == SONY as u32 && !out.is_null() => {
            *out = std::mem::zeroed();
            ((*out).Type, (*out).SubType) = (XINPUT_DEVTYPE_GAMEPAD, XINPUT_DEVSUBTYPE_GAMEPAD);
            (*out).Gamepad = XINPUT_GAMEPAD { wButtons: 0xf3ff, bLeftTrigger: 255, bRightTrigger: 255, sThumbLX: -1, sThumbLY: -1, sThumbRX: -1, sThumbRY: -1 };
            ERROR_SUCCESS
        }
        (0, Some(real), Some(pad)) if !out.is_null() => (real.capabilities)(pad, flags, out),
        _ => ERROR_DEVICE_NOT_CONNECTED,
    }
}

/// # Safety
/// Safe to call at any time.
#[no_mangle]
pub unsafe extern "system" fn XInputEnable(on: BOOL) {
    if let Some(enable) = real().and_then(|r| r.enable) {
        enable(on);
    }
}
