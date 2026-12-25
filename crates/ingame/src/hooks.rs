//! Ways into the game: its picture, its window and its mouse.
//!
//! The game's own calls are redirected through its import table and through the tables of its Direct3D and
//! DirectInput objects. Every replacement calls the original, so other mods that do the same keep working.
use crate::menu;
use std::cell::Cell;
use std::ffi::{c_void, CStr};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering::Relaxed};
use std::sync::OnceLock;
use windows::core::Interface;
use windows::Win32::Graphics::Direct3D9::{IDirect3DDevice9, IDirect3DSwapChain9};
use windows_sys::core::{BOOL, GUID, HRESULT};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Devices::HumanInterfaceDevice::{DI8DEVTYPE_1STPERSON, DI8DEVTYPE_JOYSTICK, DIDEVICEINSTANCEW};
use windows_sys::Win32::System::Diagnostics::Debug::{IMAGE_DIRECTORY_ENTRY_IMPORT, IMAGE_NT_HEADERS64};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Memory::{VirtualProtect, PAGE_EXECUTE_READWRITE};
use windows_sys::Win32::System::SystemServices::{IMAGE_DOS_HEADER, IMAGE_IMPORT_BY_NAME, IMAGE_IMPORT_DESCRIPTOR};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_CAPITAL, VK_F9, VK_NUMLOCK, VK_SCROLL};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Whether the menu is on screen. The game gets no keys, clicks or controller while it is.
pub static OPEN: AtomicBool = AtomicBool::new(false);
pub static WINDOW: AtomicIsize = AtomicIsize::new(0);

/// The original functions, by number.
static ORIGINAL: [AtomicUsize; 9] = [const { AtomicUsize::new(0) }; 9];
const CREATE_D3D: usize = 0;
const CREATE_DEVICE: usize = 1;
const PRESENT: usize = 2;
const SWAP_PRESENT: usize = 3;
const SET_CURSOR: usize = 4;
const CLIP_CURSOR: usize = 5;
const CREATE_INPUT: usize = 6;
const INPUT_DEVICE: usize = 7;
const INPUT_DEVICES: usize = 8;
static MOUSE_STATE: AtomicUsize = AtomicUsize::new(0);
static MOUSE_DATA: AtomicUsize = AtomicUsize::new(0);
static WINDOW_PROC: AtomicUsize = AtomicUsize::new(0);

/// The original function `$n`, as the type of its replacement.
macro_rules! original {
    ($slot:expr, fn($($arg:ty),*) -> $out:ty) => {
        std::mem::transmute::<usize, unsafe extern "system" fn($($arg),*) -> $out>($slot.load(Relaxed))
    };
}

unsafe fn write(slot: *mut usize, value: usize) {
    let mut old = 0;
    if VirtualProtect(slot.cast(), 8, PAGE_EXECUTE_READWRITE, &mut old) != 0 {
        slot.write(value);
        VirtualProtect(slot.cast(), 8, old, &mut old);
    }
}

/// Puts `new` into entry `n` of an object's function table. All objects of a kind share one table.
unsafe fn table(object: *mut c_void, n: usize, new: usize, original: &AtomicUsize) {
    let slot = (*object.cast::<*mut usize>()).add(n);
    if *slot != new {
        original.store(*slot, Relaxed);
        write(slot, new);
    }
}

/// Redirects one function the game program imports.
unsafe fn import(library: &str, function: &CStr, new: usize, original: &AtomicUsize) {
    let base = GetModuleHandleW(std::ptr::null()) as *const u8;
    let header = base.add((*base.cast::<IMAGE_DOS_HEADER>()).e_lfanew as usize).cast::<IMAGE_NT_HEADERS64>();
    let imports = (*header).OptionalHeader.DataDirectory[IMAGE_DIRECTORY_ENTRY_IMPORT as usize].VirtualAddress as usize;
    let mut entry = base.add(imports).cast::<IMAGE_IMPORT_DESCRIPTOR>();
    while (*entry).Name != 0 {
        let name = CStr::from_ptr(base.add((*entry).Name as usize).cast()).to_string_lossy();
        if name.eq_ignore_ascii_case(library) {
            let mut names = base.add((*entry).Anonymous.OriginalFirstThunk as usize).cast::<usize>();
            let mut slots = base.add((*entry).FirstThunk as usize).cast::<usize>() as *mut usize;
            while *names != 0 {
                if *names >> 63 == 0 && CStr::from_ptr((*base.add(*names).cast::<IMAGE_IMPORT_BY_NAME>()).Name.as_ptr().cast()) == function {
                    original.store(*slots, Relaxed);
                    write(slots, new);
                }
                (names, slots) = (names.add(1), slots.add(1));
            }
        }
        entry = entry.add(1);
    }
}

/// With or without the menu.
pub unsafe fn install_input() {
    import("dinput8.dll", c"DirectInput8Create", create_input as *const () as usize, &ORIGINAL[CREATE_INPUT]);
}

pub unsafe fn install() {
    import("d3d9.dll", c"Direct3DCreate9", create_d3d as *const () as usize, &ORIGINAL[CREATE_D3D]);
    import("user32.dll", c"SetCursorPos", set_cursor as *const () as usize, &ORIGINAL[SET_CURSOR]);
    import("user32.dll", c"ClipCursor", clip_cursor as *const () as usize, &ORIGINAL[CLIP_CURSOR]);
}

// --- the picture ---------------------------------------------------------------------------------------------

unsafe extern "system" fn create_d3d(version: u32) -> *mut c_void {
    let d3d = original!(ORIGINAL[CREATE_D3D], fn(u32) -> *mut c_void)(version);
    if !d3d.is_null() {
        table(d3d, 16, create_device as *const () as usize, &ORIGINAL[CREATE_DEVICE]);
    }
    d3d
}

unsafe extern "system" fn create_device(this: *mut c_void, adapter: u32, kind: u32, focus: HWND, flags: u32, settings: *mut c_void, out: *mut *mut c_void) -> HRESULT {
    let result = original!(ORIGINAL[CREATE_DEVICE], fn(*mut c_void, u32, u32, HWND, u32, *mut c_void, *mut *mut c_void) -> HRESULT)(
        this, adapter, kind, focus, flags, settings, out);
    if result >= 0 && !out.is_null() && !(*out).is_null() {
        WINDOW.store(focus as isize, Relaxed);
        table(*out, 17, present as *const () as usize, &ORIGINAL[PRESENT]);
        if let Some(chain) = IDirect3DDevice9::from_raw_borrowed(&*out).and_then(|d| d.GetSwapChain(0).ok()) {
            table(chain.as_raw(), 3, swap_present as *const () as usize, &ORIGINAL[SWAP_PRESENT]);
        }
    }
    result
}

thread_local! {
    static INSIDE: Cell<bool> = const { Cell::new(false) };
}

/// Draws the menu unless this call came from another one that already did.
unsafe fn before_present(device: &IDirect3DDevice9) -> bool {
    if INSIDE.replace(true) {
        return false;
    }
    let window = WINDOW.load(Relaxed) as HWND;
    if WINDOW_PROC.load(Relaxed) == 0 && !window.is_null() {
        WINDOW_PROC.store(SetWindowLongPtrW(window, GWLP_WNDPROC, window_proc as *const () as isize) as usize, Relaxed);
    }
    // Whatever goes wrong in the menu, the game goes on.
    let _ = catch_unwind(AssertUnwindSafe(|| menu::frame(device)));
    true
}

unsafe extern "system" fn present(this: *mut c_void, from: *const RECT, to: *const RECT, window: HWND, dirty: *const c_void) -> HRESULT {
    let first = IDirect3DDevice9::from_raw_borrowed(&this).is_some_and(|d| before_present(d));
    let result = original!(ORIGINAL[PRESENT], fn(*mut c_void, *const RECT, *const RECT, HWND, *const c_void) -> HRESULT)(this, from, to, window, dirty);
    if first {
        INSIDE.set(false);
    }
    result
}

unsafe extern "system" fn swap_present(this: *mut c_void, from: *const RECT, to: *const RECT, window: HWND, dirty: *const c_void, flags: u32) -> HRESULT {
    let device = IDirect3DSwapChain9::from_raw_borrowed(&this).and_then(|c| c.GetDevice().ok());
    let first = device.is_some_and(|d| before_present(&d));
    let result = original!(ORIGINAL[SWAP_PRESENT], fn(*mut c_void, *const RECT, *const RECT, HWND, *const c_void, u32) -> HRESULT)(this, from, to, window, dirty, flags);
    if first {
        INSIDE.set(false);
    }
    result
}

// --- keys, mouse ---------------------------------------------------------------------------------------------

unsafe extern "system" fn window_proc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == WM_KEYDOWN && w == VK_F9 as usize {
        if l & (1 << 30) == 0 {
            menu::toggle();
        }
        return 0;
    }
    if is_made_up(message, w) {
        return 0;
    }
    if OPEN.load(Relaxed) {
        match message {
            WM_KEYDOWN | WM_SYSKEYDOWN | WM_CHAR => {
                menu::key(message, w);
                return 0;
            }
            WM_MOUSEWHEEL => {
                menu::scroll((w >> 16) as i16 as f32 / WHEEL_DELTA as f32);
                return 0;
            }
            WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_MBUTTONDOWN | WM_MBUTTONUP => return 0,
            _ => {}
        }
    }
    match WINDOW_PROC.load(Relaxed) {
        0 => DefWindowProcW(window, message, w, l),
        original => CallWindowProcW(std::mem::transmute::<usize, WNDPROC>(original), window, message, w, l),
    }
}

/// The game keeps pulling the mouse back to the middle, which would make the menu unusable.
unsafe extern "system" fn set_cursor(x: i32, y: i32) -> BOOL {
    if OPEN.load(Relaxed) { 1 } else { original!(ORIGINAL[SET_CURSOR], fn(i32, i32) -> BOOL)(x, y) }
}

unsafe extern "system" fn clip_cursor(area: *const RECT) -> BOOL {
    original!(ORIGINAL[CLIP_CURSOR], fn(*const RECT) -> BOOL)(if OPEN.load(Relaxed) { std::ptr::null() } else { area })
}

pub unsafe fn free_cursor() {
    if ORIGINAL[CLIP_CURSOR].load(Relaxed) != 0 {
        original!(ORIGINAL[CLIP_CURSOR], fn(*const RECT) -> BOOL)(std::ptr::null());
    }
}

unsafe extern "system" fn create_input(instance: *mut c_void, version: u32, id: *const GUID, out: *mut *mut c_void, outer: *mut c_void) -> HRESULT {
    let result = original!(ORIGINAL[CREATE_INPUT], fn(*mut c_void, u32, *const GUID, *mut *mut c_void, *mut c_void) -> HRESULT)(instance, version, id, out, outer);
    if result >= 0 && !out.is_null() && !(*out).is_null() {
        table(*out, 3, input_device as *const () as usize, &ORIGINAL[INPUT_DEVICE]);
        table(*out, 4, input_devices as *const () as usize, &ORIGINAL[INPUT_DEVICES]);
    }
    result
}

type EachDevice = unsafe extern "system" fn(*const DIDEVICEINSTANCEW, *mut c_void) -> BOOL;

struct Asked {
    each: EachDevice,
    theirs: *mut c_void,
}

/// The game also looks for joysticks here. It would find the same controller a second time, with its motion sensors or
/// triggers taken for a stick that is always held: the character runs or turns by itself. Controllers only come through pad.rs.
unsafe extern "system" fn input_devices(this: *mut c_void, class: u32, each: EachDevice, theirs: *mut c_void, flags: u32) -> HRESULT {
    let mut asked = Asked { each, theirs };
    original!(ORIGINAL[INPUT_DEVICES], fn(*mut c_void, u32, EachDevice, *mut c_void, u32) -> HRESULT)(this, class, no_controllers, (&raw mut asked).cast(), flags)
}

unsafe extern "system" fn no_controllers(device: *const DIDEVICEINSTANCEW, asked: *mut c_void) -> BOOL {
    let asked = &*asked.cast::<Asked>();
    if (DI8DEVTYPE_JOYSTICK..=DI8DEVTYPE_1STPERSON).contains(&((*device).dwDevType & 0xff)) { 1 } else { (asked.each)(device, asked.theirs) }
}

unsafe extern "system" fn input_device(this: *mut c_void, id: *const GUID, out: *mut *mut c_void, outer: *mut c_void) -> HRESULT {
    let result = original!(ORIGINAL[INPUT_DEVICE], fn(*mut c_void, *const GUID, *mut *mut c_void, *mut c_void) -> HRESULT)(this, id, out, outer);
    if result >= 0 && !out.is_null() && !(*out).is_null() {
        table(*out, 9, mouse_state as *const () as usize, &MOUSE_STATE);
        table(*out, 10, mouse_data as *const () as usize, &MOUSE_DATA);
    }
    result
}

unsafe fn on_wine() -> bool {
    static WINE: OnceLock<bool> = OnceLock::new();
    *WINE.get_or_init(|| GetProcAddress(GetModuleHandleA(c"ntdll.dll".as_ptr().cast()), c"wine_get_version".as_ptr().cast()).is_some())
}

/// Wine takes some pointer jumps of the desktop, such as a window changing size, for a movement of tens of thousands: the
/// place on the screen instead of the distance. No hand moves a mouse that far between two frames.
unsafe fn is_nonsense(distance: i32) -> bool {
    distance.unsigned_abs() > 3000 && on_wine()
}

/// When the desktop has Num Lock on and Wine thinks it is off, Wine presses it before every other key. In this game Num Lock
/// is auto-run, so every key made the character start or stop running by itself. A press Wine made up is already followed by
/// the key it was made up for, sent at the very same moment. One from a real keyboard comes alone.
unsafe fn is_made_up(message: u32, key: WPARAM) -> bool {
    if !matches!(message, WM_KEYDOWN | WM_KEYUP) || !matches!(key as u16, VK_NUMLOCK | VK_CAPITAL | VK_SCROLL) || !on_wine() {
        return false;
    }
    let mut next: MSG = std::mem::zeroed();
    PeekMessageW(&mut next, std::ptr::null_mut(), WM_KEYFIRST, WM_KEYLAST, PM_NOREMOVE) != 0 && next.time == GetMessageTime() as u32
}

unsafe extern "system" fn mouse_state(this: *mut c_void, size: u32, out: *mut c_void) -> HRESULT {
    let result = original!(MOUSE_STATE, fn(*mut c_void, u32, *mut c_void) -> HRESULT)(this, size, out);
    if result >= 0 && !out.is_null() && (size == 16 || size == 20) {
        let moved = out.cast::<[i32; 2]>();
        let [x, y] = moved.read_unaligned();
        if is_nonsense(x) || is_nonsense(y) {
            moved.write_unaligned([0, 0]);
        }
    }
    if result >= 0 && OPEN.load(Relaxed) && !out.is_null() {
        if size == 16 || size == 20 {           // a mouse: movement, wheel, buttons
            let moved = out.cast::<[i32; 3]>().read_unaligned();
            menu::moved(moved[0], moved[1]);
        }
        std::ptr::write_bytes(out.cast::<u8>(), 0, size as usize);
    }
    result
}

unsafe extern "system" fn mouse_data(this: *mut c_void, size: u32, out: *mut c_void, count: *mut u32, flags: u32) -> HRESULT {
    let result = original!(MOUSE_DATA, fn(*mut c_void, u32, *mut c_void, *mut u32, u32) -> HRESULT)(this, size, out, count, flags);
    if result >= 0 && !out.is_null() && !count.is_null() {
        // X and Y (0 and 4) arrive one after the other: if one is nonsense, so is the other.
        let entry = |i: usize| out.cast::<u8>().add(i * size as usize).cast::<[i32; 2]>();
        let entries = 0..*count as usize;
        if entries.clone().any(|i| { let [what, amount] = entry(i).read_unaligned(); matches!(what, 0 | 4) && is_nonsense(amount) }) {
            for i in entries.filter(|&i| matches!(entry(i).read_unaligned()[0], 0 | 4)) {
                entry(i).cast::<i32>().add(1).write_unaligned(0);
            }
        }
    }
    if result >= 0 && OPEN.load(Relaxed) && !count.is_null() {
        if !out.is_null() {
            for i in 0..*count as usize {
                let [what, amount] = out.cast::<u8>().add(i * size as usize).cast::<[i32; 2]>().read_unaligned();
                match what {
                    0 => menu::moved(amount, 0),
                    4 => menu::moved(0, amount),
                    _ => {}
                }
            }
        }
        *count = 0;
    }
    result
}
