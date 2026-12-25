//! The launcher's end of the controller file (look::feed), and the touchpad that would otherwise be a second mouse.
use gilrs::{GamepadId, Gilrs, LinuxGamepadExt};
use look::feed::{Feed, SIZE};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// One file per launcher, in memory where the system has a place for that.
pub fn path() -> Option<PathBuf> {
    let folder = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| p.is_dir()).or_else(crate::settings::folder)?;
    Some(folder.join(format!("dcuo-rebirth-pad-{}", std::process::id())))
}

pub fn remove() {
    if let Some(path) = path() {
        let _ = fs::remove_file(path);
    }
}

/// What launchers left behind that were killed.
fn tidy(folder: &Path) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let gone = entry.file_name().to_str().and_then(|n| n.strip_prefix("dcuo-rebirth-pad-")?.parse::<u32>().ok())
            .is_some_and(|pid| !Path::new("/proc").join(pid.to_string()).exists());
        if gone {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Stays mapped until the launcher ends.
pub fn open() -> io::Result<&'static Feed> {
    let path = path().ok_or_else(|| io::Error::other("no folder for it"))?;
    path.parent().into_iter().for_each(tidy);
    let _ = fs::remove_file(&path);
    let file = OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(path)?;
    file.set_permissions(fs::Permissions::from_mode(0o600))?;
    file.set_len(SIZE as u64)?;
    unsafe {
        let at = libc::mmap(std::ptr::null_mut(), SIZE, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, file.as_raw_fd(), 0);
        if at == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        Ok(&*at.cast::<Feed>())
    }
}

/// The desktop uses a PlayStation controller's touchpad as a mouse, so a thumb resting on it turns the camera and
/// clicks. While the game runs it is ours alone, and pressing it is the button it is on console.
pub struct Touchpad {
    device: File,
    pressed: bool,
}

/// _IOW('E', 0x90, int): the device sends to nobody else until it is closed.
const GRAB: libc::c_ulong = 0x4004_4590;
const EVENT: usize = std::mem::size_of::<libc::input_event>();
const KEY: u16 = 1;
const LEFT_BUTTON: u16 = 0x110;

impl Touchpad {
    /// The one that is part of this controller.
    pub fn of(gilrs: &Gilrs, id: GamepadId) -> Option<Self> {
        let pad = gilrs.connected_gamepad(id)?;
        let whole = |event: &Path| fs::canonicalize(Path::new("/sys/class/input").join(event.file_name()?).join("device/device")).ok();
        let controller = whole(pad.devpath())?;
        let touchpad = fs::read_dir("/sys/class/input").ok()?.flatten().map(|e| e.path()).find(|event| {
            let name = fs::read_to_string(event.join("device/name")).unwrap_or_default();
            name.trim_end().ends_with("Touchpad") && event.file_name().is_some_and(|n| n.to_string_lossy().starts_with("event")) && whole(event).as_ref() == Some(&controller)
        })?;
        let device = OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(Path::new("/dev/input").join(touchpad.file_name()?)).ok()?;
        (unsafe { libc::ioctl(device.as_raw_fd(), GRAB as _, 1) } == 0).then_some(Self { device, pressed: false })
    }

    pub fn is_pressed(&mut self) -> bool {
        let mut buffer = [0u8; EVENT * 64];
        while let Ok(n) = self.device.read(&mut buffer) {
            for event in buffer[..n].chunks_exact(EVENT) {
                // After the time: type and code (two bytes each), then the value.
                let e = &event[EVENT - 8..];
                if (u16::from_ne_bytes([e[0], e[1]]), u16::from_ne_bytes([e[2], e[3]])) == (KEY, LEFT_BUTTON) {
                    self.pressed = e[4] != 0;
                }
            }
            if n < buffer.len() {
                break;
            }
        }
        self.pressed
    }
}
