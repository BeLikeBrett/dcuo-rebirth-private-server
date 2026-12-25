//! Loaded by the game when DCUO Rebirth starts it, under the name of the controller library the game asks for.
//! It is placed beside a linked copy of the game program and never in the player's own game folder.
//!
//! pad: the game gets whichever controller is in use. feed: from the launcher on Linux. sony: PlayStation ones on Windows. hooks: a place in the game's drawing and input.
//! prompts: the buttons on screen are those of that controller. menu: the developer menu (F9) on your own server. link: its connection to that server.
#![cfg(windows)]
mod draw;
mod feed;
mod hooks;
mod link;
mod menu;
mod pad;
mod prompts;
mod sony;

use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::HINSTANCE;
use windows_sys::Win32::System::SystemServices::DLL_PROCESS_ATTACH;

/// # Safety
/// Called by Windows when the game loads this file.
#[no_mangle]
pub unsafe extern "system" fn DllMain(_: HINSTANCE, reason: u32, _: *mut core::ffi::c_void) -> BOOL {
    if reason == DLL_PROCESS_ATTACH {
        prompts::install();
        hooks::install_input();
    }
    // The launcher names the server's menu port when the server is the player's own. Without one there is no menu.
    if reason == DLL_PROCESS_ATTACH && std::env::var_os("DCUO_MENU").is_some() {
        hooks::install();
    }
    1
}
