//! Live recording. A small helper runs with administrator rights, because reading network traffic
//! needs them; the window itself never does.
//!
//! The helper is this same program started as `--capture RAW SIGNAL`. It stops when SIGNAL is
//! deleted, or when the window stops refreshing it. Only DCUO connections end up in RAW.
use crate::{capfile, clean};
use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::net::SocketAddrV4;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::Duration;

#[cfg(windows)]
const NO_WINDOW: u32 = 0x0800_0000;
const WINDOW_GONE: Duration = Duration::from_secs(30);

/// How the player is asked for administrator rights.
#[derive(Clone, Copy, PartialEq)]
pub enum Ask {
    /// In a window of its own.
    Window,
    /// In the terminal the recorder runs in, where there is a way to.
    Terminal,
}

pub struct Recording {
    pub raw: PathBuf,
    signal: PathBuf,
    helper: Child,
}

/// Private working folder for unfinished recordings.
pub fn work_folder() -> io::Result<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".cache")))
    };
    let folder = base.ok_or_else(|| io::Error::other("no folder for temporary files"))?.join("dcuo-rebirth");
    fs::create_dir_all(&folder)?;
    Ok(folder)
}

pub fn raw_file() -> io::Result<PathBuf> {
    Ok(work_folder()?.join("unfinished.pcap"))
}

fn signal_file() -> io::Result<PathBuf> {
    Ok(work_folder()?.join("recording"))
}

/// The app and the one for a terminal use the same files, so only one of them can record.
pub fn is_running() -> bool {
    signal_file().and_then(fs::metadata).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|age| age < Duration::from_secs(5)))
}

/// A new empty file only this user can read. The helper never creates files itself.
fn private_file(path: &Path) -> io::Result<File> {
    let _ = fs::remove_file(path);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

impl Recording {
    pub fn start(ask: Ask) -> io::Result<Self> {
        if is_running() {
            return Err(io::Error::other("Another recording is still running. Stop that one first."));
        }
        let (raw, signal) = (raw_file()?, signal_file()?);
        private_file(&raw)?;
        private_file(&signal)?;
        let helper = elevated(&std::env::current_exe()?, &raw, &signal, ask)?;
        Ok(Self { raw, signal, helper })
    }

    /// Tells the helper the window is still here.
    pub fn refresh(&self) {
        if self.signal.exists() {
            let _ = fs::write(&self.signal, b"1");
        }
    }

    pub fn bytes(&self) -> u64 {
        fs::metadata(&self.raw).map_or(0, |m| m.len()).saturating_sub(24)
    }

    /// The helper has its rights and is listening.
    pub fn is_listening(&self) -> bool {
        fs::metadata(&self.raw).is_ok_and(|m| m.len() >= 24) || self.traffic() > 0
    }

    /// Bytes picked up so far. On Windows that is everything, and the game is sorted out when recording stops.
    pub fn traffic(&self) -> u64 {
        if cfg!(windows) { fs::metadata(self.raw.with_extension("etl")).map_or(0, |m| m.len()) } else { self.bytes() }
    }

    pub fn ask_to_stop(&self) {
        let _ = fs::remove_file(&self.signal);
    }

    /// `Some(worked)` once the helper has ended.
    pub fn ended(&mut self) -> Option<bool> {
        self.helper.try_wait().ok().flatten().map(|s| s.success())
    }
}

/// `sudo` in a terminal, and the desktop's own window everywhere else.
#[cfg(unix)]
fn elevated(program: &Path, raw: &Path, signal: &Path, ask: Ask) -> io::Result<Child> {
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    let start = |mut with: Command| with.arg("--capture").args([raw, signal]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0).spawn();
    if unsafe { libc::geteuid() } == 0 {
        return start(Command::new(program));
    }
    let sudo = |args: &[&str]| Command::new("sudo").args(args).status().is_ok_and(|s| s.success());
    if ask == Ask::Terminal && (sudo_is_open() || sudo(&["-v"])) && sudo_is_open() {
        let mut with = Command::new("sudo");
        with.args(["-n", "--"]).arg(program);
        return start(with);
    }
    let mut with = Command::new("pkexec");
    with.arg(program).arg("--capture").args([raw, signal]).spawn()
}

/// Whether recording can start without asking for a password.
#[cfg(unix)]
pub fn may_ask_nothing() -> bool {
    unsafe { libc::geteuid() == 0 || sudo_is_open() }
}

/// Windows shows its own window every time.
#[cfg(windows)]
pub fn may_ask_nothing() -> bool {
    false
}

/// Whether sudo works without asking for a password (again).
#[cfg(unix)]
fn sudo_is_open() -> bool {
    use std::process::Stdio;
    Command::new("sudo").args(["-n", "true"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

#[cfg(windows)]
fn elevated(program: &Path, raw: &Path, signal: &Path, _: Ask) -> io::Result<Child> {
    use std::os::windows::process::CommandExt;
    // In a window that is already "Run as administrator" there is nothing to ask.
    if fs::File::open("\\\\.\\PHYSICALDRIVE0").is_ok() {
        return Command::new(program).arg("--capture").args([raw, signal]).creation_flags(NO_WINDOW).spawn();
    }
    let quote = |p: &Path| p.display().to_string().replace('\'', "''");
    let script = format!(
        "$p = Start-Process -FilePath '{}' -ArgumentList '--capture \"{}\" \"{}\"' -Verb RunAs -WindowStyle Hidden -Wait -PassThru; exit $p.ExitCode",
        quote(program), quote(raw), quote(signal));
    Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", &script]).creation_flags(NO_WINDOW).spawn()
}

/// Whether the official DCUO is open on this computer. Its launcher doesn't count.
pub fn game_is_open() -> bool {
    // What only a game started by DCUO Rebirth is told. Windows doesn't show it to other programs that easily.
    #[cfg(unix)]
    let ours = |p: &fs::DirEntry| fs::read(p.path().join("cmdline")).is_ok_and(|c| c.split(|b| *b == 0).any(|a| a == b"-recapserverip=127.0.0.1"));
    #[cfg(unix)]
    return fs::read_dir("/proc").into_iter().flatten().flatten()
        .any(|p| fs::read_to_string(p.path().join("comm")).is_ok_and(|name| name.trim_end().eq_ignore_ascii_case("DCGAME.EXE")) && !ours(&p));
    #[cfg(windows)]
    return std::os::windows::process::CommandExt::creation_flags(Command::new("tasklist").args(["/NH", "/FI", "IMAGENAME eq DCGAME.EXE"]), NO_WINDOW)
        .output().is_ok_and(|o| String::from_utf8_lossy(&o.stdout).to_ascii_uppercase().contains("DCGAME"));
}

fn keep_going(signal: &Path) -> bool {
    fs::metadata(signal).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|age| age < WINDOW_GONE) || t.elapsed().is_err())
}

/// Lets through only connections that opened with the game's own handshake.
#[derive(Default)]
struct GameOnly(HashSet<SocketAddrV4>);

impl GameOnly {
    fn wants(&mut self, d: &capfile::Datagram) -> bool {
        if clean::is_connect(&d.data) {
            self.0.insert(d.to);
        }
        self.0.contains(&d.to) || self.0.contains(&d.from)
    }
}

fn open_raw(raw: &Path) -> io::Result<BufWriter<File>> {
    let mut out = BufWriter::new(OpenOptions::new().write(true).open(raw)?);
    capfile::write_header(&mut out)?;
    out.flush()?;
    Ok(out)
}

/// The helper on Linux: opens a packet socket, gives up its rights, then records.
#[cfg(target_os = "linux")]
pub fn helper(raw: &Path, signal: &Path) -> io::Result<()> {
    use std::mem::{size_of, size_of_val, zeroed};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::time::{Instant, SystemTime, UNIX_EPOCH};
    let check = |r: i32| if r < 0 { Err(io::Error::last_os_error()) } else { Ok(r) };
    let everything = (libc::ETH_P_ALL as u16).to_be();

    // SAFETY: plain system calls with valid pointers to local values of the stated sizes.
    let socket = unsafe {
        let fd = check(libc::socket(libc::AF_PACKET, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, everything as i32))?;
        let socket = OwnedFd::from_raw_fd(fd);
        let buffer = 16i32 << 20;
        libc::setsockopt(fd, libc::SOL_SOCKET, libc::SO_RCVBUFFORCE, (&buffer as *const i32).cast(), size_of_val(&buffer) as u32);
        let wait = libc::timeval { tv_sec: 0, tv_usec: 500_000 };
        check(libc::setsockopt(fd, libc::SOL_SOCKET, libc::SO_RCVTIMEO, (&wait as *const libc::timeval).cast(), size_of_val(&wait) as u32))?;
        // Kernel filter: only UDP (protocol 17 in the IPv4 header) ever reaches this program.
        let mut code = [
            libc::sock_filter { code: 0x30, jt: 0, jf: 0, k: 9 },
            libc::sock_filter { code: 0x15, jt: 0, jf: 1, k: 17 },
            libc::sock_filter { code: 0x06, jt: 0, jf: 0, k: 0xffff },
            libc::sock_filter { code: 0x06, jt: 0, jf: 0, k: 0 },
        ];
        let filter = libc::sock_fprog { len: code.len() as u16, filter: code.as_mut_ptr() };
        check(libc::setsockopt(fd, libc::SOL_SOCKET, libc::SO_ATTACH_FILTER, (&filter as *const libc::sock_fprog).cast(), size_of_val(&filter) as u32))?;
        socket
    };

    // From here on, run as the person who started the recorder.
    if let Some(uid) = ["PKEXEC_UID", "SUDO_UID"].iter().find_map(|v| std::env::var(v).ok()).and_then(|u| u.parse::<u32>().ok()).filter(|u| *u != 0) {
        // SAFETY: getpwuid's result is read at once, before any other call that could reuse it.
        unsafe {
            let user = libc::getpwuid(uid);
            let gid = if user.is_null() { std::env::var("SUDO_GID").ok().and_then(|g| g.parse().ok()).filter(|g| *g != 0) } else { Some((*user).pw_gid) };
            let gid = gid.ok_or_else(|| io::Error::other("unknown user"))?;
            check(libc::setgroups(0, std::ptr::null()))?;
            check(libc::setgid(gid))?;
            check(libc::setuid(uid))?;
            if libc::setuid(0) == 0 {
                return Err(io::Error::other("could not give up administrator rights"));
            }
        }
    }

    let (mut out, mut game) = (open_raw(raw)?, GameOnly::default());
    let (mut packet, mut last) = (vec![0u8; 65536], Instant::now());
    loop {
        // SAFETY: the buffer and address are valid for the sizes passed.
        let (size, protocol) = unsafe {
            let mut from: libc::sockaddr_ll = zeroed();
            let mut length = size_of::<libc::sockaddr_ll>() as u32;
            let size = libc::recvfrom(socket.as_raw_fd(), packet.as_mut_ptr().cast(), packet.len(), 0, (&mut from as *mut libc::sockaddr_ll).cast(), &mut length);
            (size, from.sll_protocol)
        };
        if size > 0 && protocol == (libc::ETH_P_IP as u16).to_be() {
            let ip = &packet[..size as usize];
            if capfile::udp_in_ip(ip, 0.0).is_some_and(|d| game.wants(&d)) {
                capfile::write_packet(&mut out, SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default(), ip)?;
            }
        }
        if last.elapsed() > Duration::from_millis(500) {
            last = Instant::now();
            out.flush()?;
            if !keep_going(signal) {
                return Ok(());
            }
        }
    }
}

/// The helper on Windows: uses the packet monitor that comes with Windows 10 and 11.
/// It can't tell the game apart, so its file is filtered and deleted as soon as recording stops.
#[cfg(windows)]
pub fn helper(raw: &Path, signal: &Path) -> io::Result<()> {
    let (trace, all) = (raw.with_extension("etl"), raw.with_extension("all"));
    let pktmon = |args: &[&std::ffi::OsStr]| -> io::Result<()> {
        let done = std::os::windows::process::CommandExt::creation_flags(Command::new("pktmon").args(args), NO_WINDOW).output()?;
        if done.status.success() { Ok(()) } else { Err(io::Error::other(String::from_utf8_lossy(&done.stdout).into_owned())) }
    };
    let words = |line: &str| line.split(' ').map(std::ffi::OsString::from).collect::<Vec<_>>();
    let run = |line: &str, files: &[&Path]| -> io::Result<()> {
        let words = words(line);
        let mut args: Vec<&std::ffi::OsStr> = words.iter().map(|w| w.as_os_str()).collect();
        // `*` marks where a file name goes, so names with spaces stay in one piece.
        let mut files = files.iter();
        args.iter_mut().filter(|a| **a == "*").for_each(|a| *a = files.next().map_or(*a, |f| f.as_os_str()));
        pktmon(&args)
    };
    let _ = run("stop", &[]);
    let _ = run("filter remove", &[]);
    run("filter add DCUO -t UDP", &[])?;
    let started = run("start --capture --comp nics --pkt-size 0 --file-size 2048 --file-name *", &[&trace]);
    while started.is_ok() && keep_going(signal) {
        std::thread::sleep(Duration::from_millis(500));
    }
    let stopped = run("stop", &[]);
    let _ = run("filter remove", &[]);
    let result = started.and(stopped).and_then(|_| run("etl2pcap * --out *", &[&trace, &all])).and_then(|_| keep_game(&all, raw));
    let _ = fs::remove_file(&trace);
    let _ = fs::remove_file(&all);
    result
}

/// Copies only the game's connections from a full capture.
#[cfg(any(windows, test))]
fn keep_game(all: &Path, raw: &Path) -> io::Result<()> {
    let (mut out, mut game, mut result) = (open_raw(raw)?, GameOnly::default(), Ok(()));
    capfile::read(io::BufReader::new(File::open(all)?), |d| {
        if game.wants(&d) && result.is_ok() {
            result = capfile::write_packet(&mut out, Duration::from_secs_f64(d.time.max(0.0)), &capfile::ip_of(&d));
        }
    })?;
    result?;
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_game_is_kept() {
        let folder = std::env::temp_dir().join(format!("dcuo-recorder-test-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (all, raw) = (folder.join("all"), folder.join("raw"));
        let mut file = Vec::new();
        capfile::write_header(&mut file).unwrap();
        let hello = dcuo_net::wire::connect(7, "x");
        for (from, to, data) in [
            ("10.0.0.1:5", "8.8.8.8:53", &b"a dns question"[..]),
            ("10.0.0.1:6", "64.1.1.1:9000", &hello),
            ("64.1.1.1:9000", "10.0.0.1:6", b"\0\x02 game"),
            ("10.0.0.1:7", "1.1.1.1:443", b"a video call"),
        ] {
            let d = capfile::Datagram { time: 1.0, from: from.parse().unwrap(), to: to.parse().unwrap(), data: data.to_vec() };
            capfile::write_packet(&mut file, Duration::from_secs(1), &capfile::ip_of(&d)).unwrap();
        }
        fs::write(&all, file).unwrap();
        private_file(&raw).unwrap();
        keep_game(&all, &raw).unwrap();
        let mut ports = Vec::new();
        capfile::read(File::open(&raw).unwrap(), |d| ports.push((d.from.port(), d.to.port()))).unwrap();
        fs::remove_dir_all(folder).unwrap();
        assert_eq!(ports, [(6, 9000), (9000, 6)]);
    }
}
