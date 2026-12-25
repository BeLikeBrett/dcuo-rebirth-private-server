//! The controller as the launcher sees it (look::feed). Linux only: there the launcher names the file to read.
use look::{feed::{Feed, SILENT, SIZE}, sony::State};
use std::sync::{Mutex, OnceLock};
use std::{ptr, time::Instant};
use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows_sys::Win32::System::Memory::{CreateFileMappingW, MapViewOfFile, FILE_MAP_READ, FILE_MAP_WRITE, PAGE_READWRITE};

/// Stays mapped until the game ends.
fn feed() -> Option<&'static Feed> {
    static FEED: OnceLock<Option<&'static Feed>> = OnceLock::new();
    *FEED.get_or_init(|| unsafe {
        let name: Vec<u16> = std::env::var("DCUO_FEED").ok()?.replace('/', "\\").encode_utf16().chain([0]).collect();
        let file = CreateFileW(name.as_ptr(), GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, ptr::null(), OPEN_EXISTING, 0, ptr::null_mut());
        if file == INVALID_HANDLE_VALUE {
            return None;
        }
        let mapping = CreateFileMappingW(file, ptr::null(), PAGE_READWRITE, 0, SIZE as u32, ptr::null());
        CloseHandle(file);
        if mapping.is_null() {
            return None;
        }
        let view = MapViewOfFile(mapping, FILE_MAP_READ | FILE_MAP_WRITE, 0, 0, SIZE);
        CloseHandle(mapping);
        view.Value.cast::<Feed>().as_ref()
    })
}

/// None: no controller there, or the launcher is gone.
pub fn state() -> Option<State> {
    static HEARD: Mutex<Option<(u32, Instant)>> = Mutex::new(None);
    let feed = feed()?;
    let beat = feed.beat()?;
    let mut heard = HEARD.lock().ok()?;
    match *heard {
        Some((last, at)) if last == beat && at.elapsed() > SILENT => return None,
        Some((last, _)) if last == beat => {}
        _ => *heard = Some((beat, Instant::now())),
    }
    feed.read()
}

pub fn shake(motors: [u16; 2]) {
    if let Some(feed) = feed() {
        feed.shake(motors);
    }
}
