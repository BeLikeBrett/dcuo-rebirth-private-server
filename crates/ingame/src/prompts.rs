//! Button prompts like on console: the game's own ones, for the controller in your hands.
//!
//! The interface is the same on every platform and draws the buttons of the console it is told it runs on. The PC game
//! says "none", which leaves the button spots empty. Here that answer becomes the controller in use: PS4, PS5 or Xbox.
use crate::pad;
use std::ffi::{c_char, c_void, CStr};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use windows_sys::Win32::System::Diagnostics::Debug::{FlushInstructionCache, IMAGE_NT_HEADERS64, IMAGE_SECTION_HEADER};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{VirtualAlloc, VirtualProtect, MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE};
use windows_sys::Win32::System::SystemServices::IMAGE_DOS_HEADER;
use windows_sys::Win32::System::Threading::GetCurrentProcess;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Xbox,
    Ps4,
    Ps5,
}

/// What the game tells its interface about the platform, and who that is true for. "PS3" is any PlayStation.
const PLATFORMS: [(&CStr, &[Kind]); 6] = [
    (c"isPS", &[Kind::Ps4, Kind::Ps5]),
    (c"isPS3", &[Kind::Ps4, Kind::Ps5]),
    (c"isPS4", &[Kind::Ps4]),
    (c"isPS5", &[Kind::Ps5]),
    (c"isXBoxOne", &[Kind::Xbox]),
    (c"isXBox", &[Kind::Xbox]),
];
/// Set again whenever the player goes from controller to keyboard or back.
const IN_USE: &CStr = c"isGamepad";

/// A value for the interface. Only these two kinds are used for yes and no.
#[repr(C)]
struct Value {
    object: *mut c_void,
    kind: u32,
    _unused: u32,
    data: u64,
}
const YES_NO: u32 = 2;
const NUMBER: u32 = 5;

impl Value {
    fn yes(&self) -> bool {
        if self.kind == NUMBER { f64::from_bits(self.data) != 0.0 } else { self.data & 0xff != 0 }
    }
}

type SetVariable = unsafe extern "system" fn(*mut c_void, *const c_char, *mut Value, u32) -> u8;
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static GAMEPAD: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn set_variable(movie: *mut c_void, name: *const c_char, value: *mut Value, how: u32) -> u8 {
    let original: SetVariable = std::mem::transmute(ORIGINAL.load(Relaxed));
    let called = CStr::from_ptr(name);
    if called == IN_USE {
        GAMEPAD.store((*value).yes(), Relaxed);
        for (name, _) in PLATFORMS {
            let mut now = Value { object: std::ptr::null_mut(), kind: YES_NO, _unused: 0, data: applies(name) as u64 };
            original(movie, name.as_ptr(), &mut now, how);
        }
    } else if applies(called) {
        match (*value).kind {
            YES_NO => (*value).data = 1,
            NUMBER => (*value).data = 1f64.to_bits(),
            _ => {}
        }
    }
    original(movie, name, value, how)
}

fn applies(name: &CStr) -> bool {
    held().is_some_and(|kind| PLATFORMS.iter().any(|(n, kinds)| *n == name && kinds.contains(&kind)))
}

/// The controller the player is using, none for mouse and keyboard.
fn held() -> Option<Kind> {
    GAMEPAD.load(Relaxed).then(pad::kind).flatten()
}

/// Menus ask which controller there is, as a number.
type SetNumber = unsafe extern "system" fn(*mut c_void, f64) -> usize;
static SET_NUMBER: AtomicUsize = AtomicUsize::new(0);

unsafe extern "system" fn controller_type(answer: *mut c_void, number: f64) -> usize {
    let original: SetNumber = std::mem::transmute(SET_NUMBER.load(Relaxed));
    // Asked once, when a menu loads: a controller that is connected counts even if it isn't in use yet.
    original(answer, match pad::connected().then(pad::kind).flatten() {
        Some(Kind::Ps4 | Kind::Ps5) => 0.0,
        Some(Kind::Xbox) => 2.0,
        None => number,
    })
}

/// Button pictures inside a text ("Hold X to talk") are named after the platform and the button.
type NewText = unsafe extern "system" fn(*mut c_void, *const c_char) -> usize;
static NEW_TEXT: AtomicUsize = AtomicUsize::new(0);

unsafe extern "system" fn picture(text: *mut c_void, name: *const c_char) -> usize {
    let original: NewText = std::mem::transmute(NEW_TEXT.load(Relaxed));
    original(text, match held() {
        Some(Kind::Ps4 | Kind::Ps5) => c"token_ps3_".as_ptr(),
        Some(Kind::Xbox) => c"token_xbox_".as_ptr(),
        None => name,
    })
}

/// The game program's sections: where each starts, how long it is and whether it is code.
unsafe fn sections(base: *mut u8) -> Vec<(usize, &'static mut [u8], bool)> {
    let header = base.add((*base.cast::<IMAGE_DOS_HEADER>()).e_lfanew as usize).cast::<IMAGE_NT_HEADERS64>();
    let first = (&raw const (*header).OptionalHeader).cast::<u8>().add((*header).FileHeader.SizeOfOptionalHeader as usize).cast::<IMAGE_SECTION_HEADER>();
    (0..(*header).FileHeader.NumberOfSections as usize).map(|i| {
        let s = &*first.add(i);
        let at = base.add(s.VirtualAddress as usize);
        (at as usize, std::slice::from_raw_parts_mut(at, s.Misc.VirtualSize.min(s.SizeOfRawData) as usize), s.Characteristics & 0x2000_0000 != 0)
    }).collect()
}

/// The button's name is added to that. These two are the only ones that differ between PS4 and PS5.
type Append = unsafe extern "system" fn(*mut c_void, *mut c_void, *const c_char) -> usize;
static APPEND: AtomicUsize = AtomicUsize::new(0);

unsafe extern "system" fn button(text: *mut c_void, out: *mut c_void, key: *const c_char) -> usize {
    static OWN: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
    let original: Append = std::mem::transmute(APPEND.load(Relaxed));
    let own = match held() {
        Some(Kind::Ps4) => Some((&OWN[0], c"token_ps4_")),
        Some(Kind::Ps5) => Some((&OWN[1], c"token_ps5_")),
        _ => None,
    };
    if let Some((text, name)) = own.filter(|_| !key.is_null() && [c"XboxTypeS_Back", c"XboxTypeS_Start"].contains(&CStr::from_ptr(key))) {
        if text.load(Relaxed) == 0 {
            let new: NewText = std::mem::transmute(NEW_TEXT.load(Relaxed));
            new(text.as_ptr().cast(), name.as_ptr());
        }
        return original(text.as_ptr().cast(), out, key);
    }
    original(text, out, key)
}

/// Memory of our own close enough to the game's code for its short calls.
unsafe fn near(base: usize) -> Option<*mut u8> {
    (0x0400_0000..0x6000_0000).step_by(0x10_0000)
        .map(|away| VirtualAlloc((base + away) as *const c_void, 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE).cast::<u8>())
        .find(|p| !p.is_null())
}

/// Where a 4-byte distance in the code leads.
fn leads(at: usize, code: &[u8], i: usize) -> usize {
    (at + i + 4).wrapping_add_signed(i32::from_le_bytes(code[i..i + 4].try_into().unwrap()) as isize)
}

/// The next call within `range`: where its distance is and what it calls.
fn call(at: usize, code: &[u8], range: std::ops::Range<usize>) -> Option<(usize, usize)> {
    code.get(range.start..range.end + 5)?;
    range.into_iter().find(|&c| code[c] == 0xe8).map(|c| (at + c + 1, leads(at, code, c + 1)))
}

/// Sends the game's calls to our functions. Each group is changed only if all of it looks as expected.
pub unsafe fn install() {
    let base = GetModuleHandleW(std::ptr::null()) as *mut u8;
    let sections = sections(base);
    let find = |text: &CStr| {
        let text = text.to_bytes_with_nul();
        sections.iter().filter(|s| !s.2).flat_map(|(at, b, _)| {
            (1..b.len().saturating_sub(text.len())).filter(|&i| b[i] == text[0] && b[i - 1] == 0 && b[i..].starts_with(text)).map(|i| at + i).collect::<Vec<_>>()
        }).collect::<Vec<_>>()
    };
    let flags: Vec<usize> = PLATFORMS.iter().map(|p| p.0).chain([IN_USE]).flat_map(find).collect();
    let (asked, pictures) = (find(c"getControllerType"), find(c"token_pc_"));
    let (mut set, mut kinds, mut texts, mut buttons) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (at, code, _) in sections.iter().filter(|s| s.2) {
        for i in 0..code.len().saturating_sub(128) {
            if code[i..i + 3] != [0x48, 0x8d, 0x15] {                       // lea rdx, a text
                continue;
            }
            let text = leads(*at, code, i + 3);
            if flags.contains(&text) {
                set.extend(call(*at, code, i + 7..i + 16));
            } else if pictures.contains(&text) {
                let start = call(*at, code, i + 7..i + 20);
                texts.extend(start);
                buttons.extend(start.and_then(|(c, _)| call(*at, code, c + 4 - at..c + 30 - at)));
            } else if asked.contains(&text) {
                let number = (i..i + 64).find(|&n| code[n..n + 4] == [0xf2, 0x0f, 0x10, 0x0d]);     // movsd xmm1, a number
                kinds.extend(number.and_then(|n| call(*at, code, n + 8..n + 20)));
            }
        }
    }
    let Some(page) = near(base as usize) else { return };
    let groups = [
        (set, 8, &ORIGINAL, set_variable as *const () as usize),
        (kinds, 1, &SET_NUMBER, controller_type as *const () as usize),
        (texts, 1, &NEW_TEXT, picture as *const () as usize),
        (buttons, 1, &APPEND, button as *const () as usize),
    ];
    for (n, (calls, least, original, ours)) in groups.into_iter().enumerate() {
        if calls.len() < least || calls.iter().any(|c| c.1 != calls[0].1) {
            continue;
        }
        original.store(calls[0].1, Relaxed);
        let step = page.add(n * 16);
        let mut jump = vec![0x48, 0xb8];                                    // mov rax, ours; jmp rax
        jump.extend(ours.to_le_bytes());
        jump.extend([0xff, 0xe0]);
        std::ptr::copy_nonoverlapping(jump.as_ptr(), step, jump.len());
        for (at, _) in calls {
            let mut old = 0;
            if VirtualProtect(at as *const c_void, 4, PAGE_EXECUTE_READWRITE, &mut old) != 0 {
                (at as *mut i32).write_unaligned((step as isize - (at + 4) as isize) as i32);
                VirtualProtect(at as *const c_void, 4, old, &mut old);
            }
        }
    }
    FlushInstructionCache(GetCurrentProcess(), std::ptr::null(), 0);
}
