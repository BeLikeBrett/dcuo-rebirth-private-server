//! PlayStation controllers on Windows. Windows only knows how to turn Xbox ones into something the game reads, so
//! ours are read from the device itself. On Linux, Proton already hands them over as Xbox controllers.
use look::sony::{read, State, PRODUCTS, SHORTEST, VENDOR};
use crate::prompts::Kind;
use std::sync::{atomic::{AtomicBool, Ordering::Relaxed}, Mutex, Once};
use std::{ptr, thread, time::Duration};
use windows_sys::core::GUID;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{CM_Get_Device_Interface_ListW, CM_Get_Device_Interface_List_SizeW, CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CR_SUCCESS};
use windows_sys::Win32::Devices::HumanInterfaceDevice::{HidD_FreePreparsedData, HidD_GetAttributes, HidD_GetHidGuid, HidD_GetPreparsedData, HidP_GetCaps, HIDD_ATTRIBUTES, HIDP_CAPS, HIDP_STATUS_SUCCESS};
use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_READ, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{CreateFileW, ReadFile, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::UI::Input::XboxController::XINPUT_GAMEPAD;

/// The one that is plugged in, as it was a few milliseconds ago.
static NOW: Mutex<Option<State>> = Mutex::new(None);
static PS5: AtomicBool = AtomicBool::new(false);

pub fn kind() -> Kind {
    if PS5.load(Relaxed) { Kind::Ps5 } else { Kind::Ps4 }
}

pub fn state() -> Option<XINPUT_GAMEPAD> {
    static START: Once = Once::new();
    START.call_once(|| {
        if !on_wine() || std::env::var_os("DCUO_SONY").is_some() {      // the variable is for tests
            thread::spawn(|| loop {
                follow();
                thread::sleep(Duration::from_secs(2));
            });
        }
    });
    let s = (*NOW.lock().ok()?)?;
    Some(XINPUT_GAMEPAD { wButtons: s.buttons, bLeftTrigger: s.triggers[0], bRightTrigger: s.triggers[1], sThumbLX: s.left[0], sThumbLY: s.left[1], sThumbRX: s.right[0], sThumbRY: s.right[1] })
}

fn on_wine() -> bool {
    let name: Vec<u16> = "ntdll.dll\0".encode_utf16().collect();
    unsafe { GetProcAddress(GetModuleHandleW(name.as_ptr()), c"wine_get_version".as_ptr().cast()) }.is_some()
}

/// Reads the first PlayStation controller there is until it is gone.
fn follow() {
    let Some((device, product, length)) = devices().iter().find_map(|path| open(path)) else { return };
    PS5.store(look::sony::is_ps5(product), Relaxed);
    let mut message = vec![0u8; length];
    let mut got = 0;
    while unsafe { ReadFile(device, message.as_mut_ptr(), length as u32, &mut got, ptr::null_mut()) } != 0 {
        if let (Some(state), Ok(mut now)) = (read(product, &message[..got as usize]), NOW.lock()) {
            *now = Some(state);
        }
    }
    unsafe { CloseHandle(device) };
    if let Ok(mut now) = NOW.lock() {
        *now = None;
    }
}

/// Every input device of the right maker, each name ending in a zero.
fn devices() -> Vec<Vec<u16>> {
    unsafe {
        let mut kind: GUID = std::mem::zeroed();
        HidD_GetHidGuid(&mut kind);
        let mut size = 0;
        if CM_Get_Device_Interface_List_SizeW(&mut size, &kind, ptr::null(), CM_GET_DEVICE_INTERFACE_LIST_PRESENT) != CR_SUCCESS {
            return Vec::new();
        }
        let mut names = vec![0u16; size as usize];
        if CM_Get_Device_Interface_ListW(&kind, ptr::null(), names.as_mut_ptr(), size, CM_GET_DEVICE_INTERFACE_LIST_PRESENT) != CR_SUCCESS {
            return Vec::new();
        }
        names.split(|&c| c == 0).filter(|name| {
            let name = String::from_utf16_lossy(name).to_lowercase();
            name.contains(&format!("{VENDOR:04x}")) && !name.contains("ig_")     // ig_: another program's Xbox version of it
        }).map(|name| name.iter().copied().chain([0]).collect()).collect()
    }
}

fn open(path: &[u16]) -> Option<(HANDLE, u16, usize)> {
    unsafe {
        let device = CreateFileW(path.as_ptr(), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE, ptr::null(), OPEN_EXISTING, 0, ptr::null_mut());
        if device == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut about: HIDD_ATTRIBUTES = std::mem::zeroed();
        about.Size = size_of::<HIDD_ATTRIBUTES>() as u32;
        let (mut layout, mut caps): (_, HIDP_CAPS) = (0, std::mem::zeroed());
        let known = HidD_GetAttributes(device, &mut about) && about.VendorID == VENDOR && PRODUCTS.contains(&about.ProductID) && HidD_GetPreparsedData(device, &mut layout);
        if known {
            let fine = HidP_GetCaps(layout, &mut caps) == HIDP_STATUS_SUCCESS;
            HidD_FreePreparsedData(layout);
            let length = caps.InputReportByteLength as usize;
            if fine && (caps.UsagePage, caps.Usage) == (1, 5) && length >= SHORTEST {       // a game controller, not its touchpad
                return Some((device, about.ProductID, length));
            }
        }
        CloseHandle(device);
        None
    }
}
