//! Keeps the app up to date: asks GitHub for a newer release, checks it, and swaps it in beside the running one.
//!
//! Everything happens in the app's own folder. The new files wait in `.update/new`, the ones they replace go to
//! `.update/old`, and those come back if the new version doesn't open its window. Characters and settings are elsewhere.
use eframe::egui::Context;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use std::{env, thread};

const RELEASES: &str = "https://api.github.com/repos/BeLikeBrett/dcuo-rebirth-private-server/releases?per_page=30";
const DOWNLOADS: &str = "https://github.com/BeLikeBrett/dcuo-rebirth-private-server/releases/download";
pub const PAGE: &str = "https://github.com/BeLikeBrett/dcuo-rebirth-private-server/releases/latest";
pub const VERSION: &str = concat!("v", env!("CARGO_PKG_VERSION"));

const PROGRAM: &str = if cfg!(windows) { "dcuo-rebirth.exe" } else { "dcuo-rebirth" };
const ASSET: &str = if cfg!(windows) { "dcuo-rebirth-windows.zip" } else { "dcuo-rebirth-linux.tar.gz" };
const LARGEST: u64 = 1 << 30;
/// How long the new version may take to show its window.
const PATIENCE: Duration = Duration::from_secs(60);
/// Fingerprints of the server's files as they were packed, to notice a server someone changed.
const PACKED: &str = "server.sha256";

#[derive(Clone, PartialEq, Debug)]
pub struct Release {
    pub tag: String,
    size: u64,
    sha256: String,
}

fn version(tag: &str) -> Option<[u32; 3]> {
    let mut parts = tag.strip_prefix('v')?.split('.').map(|p| p.bytes().all(|b| b.is_ascii_digit()).then(|| p.parse().ok())?);
    let found = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(found)
}

/// The newest release above `current` that has a checkable download for this system. Recordings are releases too, with other tags.
fn newest(json: &[u8], current: &str) -> io::Result<Option<Release>> {
    #[derive(Deserialize)]
    struct Entry {
        tag_name: String,
        draft: bool,
        prerelease: bool,
        assets: Vec<Asset>,
    }
    #[derive(Deserialize)]
    struct Asset {
        name: String,
        size: u64,
        digest: Option<String>,
    }
    let list: Vec<Entry> = serde_json::from_slice(json)?;
    Ok(list.into_iter()
        .filter(|e| !e.draft && !e.prerelease && version(&e.tag_name) > version(current))
        .filter_map(|e| {
            let asset = e.assets.into_iter().find(|a| a.name == ASSET && a.size <= LARGEST)?;
            let sha256 = asset.digest?.strip_prefix("sha256:")?.to_ascii_lowercase();
            (sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit())).then_some(Release { tag: e.tag_name, size: asset.size, sha256 })
        })
        .max_by_key(|r| version(&r.tag)))
}

#[allow(deprecated)] // ring builds everywhere without extra tools
pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .tls_config(ureq::tls::TlsConfig::builder().unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider())).build())
        .user_agent(concat!("dcuo-rebirth/", env!("CARGO_PKG_VERSION")))
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_recv_body(Some(Duration::from_secs(3600)))
        .build().into()
}

fn check() -> io::Result<Option<Release>> {
    let mut answer = agent().get(RELEASES).call().map_err(io::Error::other)?;
    newest(&answer.body_mut().read_to_vec().map_err(io::Error::other)?, VERSION)
}

/// Copies a download to a file and refuses it unless it is exactly what the release lists.
fn receive(from: impl Read, to: &Path, release: &Release, got: &AtomicU64) -> io::Result<()> {
    let (mut from, mut file, mut sum) = (from.take(release.size + 1), File::create(to)?, Sha256::new());
    let mut part = vec![0; 1 << 16];
    loop {
        let n = from.read(&mut part)?;
        if n == 0 {
            break;
        }
        file.write_all(&part[..n])?;
        sum.update(&part[..n]);
        got.fetch_add(n as u64, Relaxed);
    }
    let hex: String = sum.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if got.load(Relaxed) != release.size || hex != release.sha256 {
        return Err(io::Error::other("The download came in damaged. Try again."));
    }
    file.sync_all()
}

/// Where an entry of the download goes, without its outer folder. `None` for the outer folder itself.
fn place(entry: &Path) -> io::Result<Option<PathBuf>> {
    let mut parts = Vec::new();
    for part in entry.components() {
        match part {
            Component::Normal(p) if !p.to_string_lossy().contains(['\\', ':']) => parts.push(p),
            _ => return Err(unsafe_entry(entry)),
        }
    }
    Ok((parts.len() > 1).then(|| parts[1..].iter().collect()))
}

fn unsafe_entry(entry: &Path) -> io::Error {
    io::Error::other(format!("The download has a file that doesn't belong: {}", entry.display()))
}

/// Whether a link stays inside: some `..`, no more than it is deep, then plain names.
fn stays_inside(at: &Path, target: &Path) -> bool {
    let up = target.components().take_while(|c| *c == Component::ParentDir).count();
    up < at.components().count() && target.components().skip(up).all(|c| matches!(c, Component::Normal(_)))
}

fn unpack(file: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    let root = to.canonicalize()?;
    // Makes the folder an entry goes in. It must not be reached through a link.
    let prepare = |entry: &Path, at: &Path| {
        let folder = root.join(at.parent().unwrap_or(Path::new("")));
        fs::create_dir_all(&folder)?;
        if folder.canonicalize()? == folder { Ok(root.join(at)) } else { Err(unsafe_entry(entry)) }
    };
    if file.extension().is_some_and(|e| e == "zip") {
        let mut zip = zip::ZipArchive::new(BufReader::new(File::open(file)?)).map_err(io::Error::other)?;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(io::Error::other)?;
            let name = PathBuf::from(entry.name());
            let Some(at) = place(&name)? else { continue };
            let path = prepare(&name, &at)?;
            if entry.is_dir() {
                fs::create_dir_all(path)?;
            } else if entry.is_file() {
                io::copy(&mut entry, &mut File::create_new(path)?)?;
            } else {
                return Err(unsafe_entry(&name));
            }
        }
    } else {
        for entry in tar::Archive::new(flate2::read::GzDecoder::new(BufReader::new(File::open(file)?))).entries()? {
            let mut entry = entry?;
            let name = entry.path()?.into_owned();
            let Some(at) = place(&name)? else { continue };
            let kind = entry.header().entry_type();
            let fine = kind.is_file() || kind.is_dir() || kind.is_symlink() && entry.link_name()?.is_some_and(|t| stays_inside(&at, &t));
            if !fine {
                return Err(unsafe_entry(&name));
            }
            entry.unpack(prepare(&name, &at)?)?;
        }
    }
    if whole(&root) {
        return Ok(());
    }
    Err(io::Error::other("The download is missing files."))
}

/// Whether a folder has the program and the server with its world.
fn whole(folder: &Path) -> bool {
    folder.join(PROGRAM).is_file() && folder.join("server/world").is_dir()
}

fn names(folder: &Path) -> io::Result<Vec<String>> {
    fs::read_dir(folder)?.map(|e| e?.file_name().into_string().map_err(|_| io::Error::other("a file name isn't readable"))).collect()
}

/// Windows refuses for a moment while something still reads the file, such as a virus scanner.
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    let tries = if cfg!(windows) { 20 } else { 0 };
    for _ in 0..tries {
        match fs::rename(from, to) {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => thread::sleep(Duration::from_millis(150)),
            done => return done,
        }
    }
    fs::rename(from, to)
}

/// The folder the download was extracted to.
#[derive(Clone)]
struct Install(PathBuf);

impl Install {
    /// Only a folder that looks like the download is ever updated.
    fn here() -> Option<Self> {
        let program = env::current_exe().ok()?;
        let folder = program.parent()?;
        (program.file_name()? == PROGRAM && whole(folder)).then(|| Self(folder.to_owned()))
    }

    fn update(&self, name: &str) -> PathBuf {
        self.0.join(".update").join(name)
    }

    /// Starts with an empty `.update`. Fails when the folder can't be written to.
    fn begin(&self) -> io::Result<()> {
        match fs::remove_dir_all(self.0.join(".update")) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => fs::create_dir(self.0.join(".update"))?,
        }
        // Everything is replaced by renaming inside this folder, so this is the permission that counts.
        fs::write(self.update("test"), "")?;
        rename(&self.update("test"), &self.0.join(".update-test"))?;
        fs::remove_file(self.0.join(".update-test"))
    }

    /// Puts the new files in place, the program last.
    fn swap(&self) -> io::Result<()> {
        let mut list = names(&self.update("new"))?;
        list.sort_by_key(|n| n == PROGRAM);
        fs::create_dir_all(self.update("old"))?;
        fs::write(self.update("names"), serde_json::to_vec(&list)?)?;
        let moved = list.iter().try_for_each(|name| {
            let now = self.0.join(name);
            if fs::symlink_metadata(&now).is_ok() {
                rename(&now, &self.update("old").join(name))?;
            }
            rename(&self.update("new").join(name), &now)
        });
        moved.inspect_err(|_| drop(self.restore()))
    }

    /// Undoes `swap`, however far it got.
    fn restore(&self) -> io::Result<()> {
        let list: Vec<String> = serde_json::from_slice(&fs::read(self.update("names"))?)?;
        for name in &list {
            let (now, new, old) = (self.0.join(name), self.update("new").join(name), self.update("old").join(name));
            if fs::symlink_metadata(&new).is_err() && fs::symlink_metadata(&now).is_ok() {
                rename(&now, &new)?;
            }
            if fs::symlink_metadata(&old).is_ok() {
                rename(&old, &now)?;
            }
        }
        fs::remove_file(self.update("names"))
    }

    fn half_done(&self) -> bool {
        self.update("names").is_file() && names(&self.update("new")).is_ok_and(|n| !n.is_empty())
    }

    /// Removes the old version and anything a stopped download left. A server someone changed is kept; returns the folder it is in.
    fn finish(&self) -> io::Result<Option<String>> {
        let (old, swapped) = (self.update("old"), self.update("names").is_file());
        let mut kept = None;
        if swapped && old.join("server").is_dir() && changed(&old) {
            let name = (1..).map(|n| if n == 1 { "my-server".to_owned() } else { format!("my-server-{n}") })
                .find(|n| fs::symlink_metadata(self.0.join(n)).is_err()).ok_or_else(|| io::Error::other("no free name"))?;
            rename(&old.join("server"), &self.0.join(&name))?;
            kept = Some(name);
        }
        if swapped {
            fs::remove_file(self.update("names"))?;
            // Up to 0.2.1 the server was a Python program with its own Python beside it. Nothing uses that any more.
            let python = self.0.join("python");
            if python.join("bin/python3").exists() || python.join("python.exe").is_file() {
                let _ = fs::remove_dir_all(python);
            }
        }
        // On Windows the old program can't be deleted until it has closed.
        for _ in 0..40 {
            if fs::remove_dir_all(self.0.join(".update")).is_ok() {
                break;
            }
            thread::sleep(Duration::from_millis(250));
        }
        Ok(kept)
    }
}

/// Whether the server in this folder differs from how it was packed. Unknown counts as changed.
fn changed(folder: &Path) -> bool {
    fn walk(at: &Path, name: &str, out: &mut Vec<(String, PathBuf)>) -> io::Result<()> {
        for entry in fs::read_dir(at)? {
            let entry = entry?;
            let name = format!("{name}/{}", entry.file_name().to_string_lossy());
            if entry.file_type()?.is_dir() {
                walk(&entry.path(), &name, out)?;
            } else {
                out.push((name, entry.path()));
            }
        }
        Ok(())
    }
    let same = || -> io::Result<bool> {
        let packed = fs::read_to_string(folder.join(PACKED))?;
        let mut packed: Vec<(&str, &str)> = packed.lines().filter_map(|l| l.split_once(' ')).map(|(sum, name)| (name.trim_start_matches([' ', '*']), sum)).collect();
        let mut files = Vec::new();
        walk(&folder.join("server"), "server", &mut files)?;
        packed.sort();
        files.sort();
        Ok(packed.len() == files.len() && packed.iter().zip(&files).all(|((name, sum), (file, path))| {
            name == file && fs::read(path).is_ok_and(|b| Sha256::digest(b).iter().map(|b| format!("{b:02x}")).collect::<String>() == *sum)
        }))
    };
    !same().unwrap_or(false)
}

enum Phase {
    /// Nothing newer, or not looked.
    Quiet,
    Available(Release),
    Fetching(Release, Arc<AtomicU64>),
    /// Unpacked, waiting for the game or server to close.
    Ready(Release),
    Swapping(Release),
    /// The new version is opening. It says so by writing `.update/started`.
    Starting(Release, Child, Instant),
}

enum Event {
    Found(Release),
    Fetched(io::Result<()>),
    Started(io::Result<Child>),
    Kept(String),
}

pub struct Updater {
    install: Option<Install>,
    phase: Phase,
    frames: u32,
    events: (Sender<Event>, Receiver<Event>),
}

/// What the window should do about an update.
pub enum Outcome {
    Say(String),
    OpenPage,
    Close,
}

impl Updater {
    pub fn new(ctx: &Context, look: bool) -> Self {
        let updater = Self { install: Install::here(), phase: Phase::Quiet, frames: 0, events: channel() };
        if let Some(install) = updater.install.as_ref().filter(|i| i.half_done()) {
            let _ = install.restore();
        }
        if look {
            updater.look(ctx);
        }
        updater
    }

    fn background(&self, ctx: &Context, work: impl FnOnce() -> Option<Event> + Send + 'static) {
        let (send, ctx) = (self.events.0.clone(), ctx.clone());
        thread::spawn(move || {
            if let Some(event) = work() {
                let _ = send.send(event);
                ctx.request_repaint();
            }
        });
    }

    /// Being offline is no reason to bother anyone, so a failed look stays quiet.
    pub fn look(&self, ctx: &Context) {
        self.background(ctx, || check().ok().flatten().map(Event::Found));
    }

    /// What its button says, what pressing it does, and whether it can be pressed. Nothing when this is the newest version.
    pub fn button(&self) -> Option<(String, String, bool)> {
        Some(match &self.phase {
            Phase::Quiet => return None,
            Phase::Available(r) => ("Update".into(), format!("{} is out. You're on {VERSION}.", r.tag), true),
            Phase::Fetching(r, got) => (format!("{}%", (got.load(Relaxed) * 100 / r.size.max(1)).min(100)), format!("Downloading {}", r.tag), false),
            Phase::Ready(r) => ("Install".into(), format!("{} is ready. The launcher restarts.", r.tag), true),
            Phase::Swapping(r) | Phase::Starting(r, ..) => ("Restarting".into(), format!("Starting {}", r.tag), false),
        })
    }

    /// The app's files are being replaced, so nothing may be started from them.
    pub fn is_swapping(&self) -> bool {
        matches!(self.phase, Phase::Swapping(_) | Phase::Starting(..))
    }

    pub fn press(&mut self, ctx: &Context, busy: bool) -> Option<Outcome> {
        match std::mem::replace(&mut self.phase, Phase::Quiet) {
            Phase::Available(release) => {
                let Some(install) = self.install.clone().filter(|i| i.begin().is_ok()) else {
                    self.phase = Phase::Available(release);
                    return Some(Outcome::OpenPage);
                };
                let got = Arc::new(AtomicU64::new(0));
                self.phase = Phase::Fetching(release.clone(), got.clone());
                self.background(ctx, move || {
                    let file = install.update(ASSET);
                    let done = agent().get(format!("{DOWNLOADS}/{}/{ASSET}", release.tag)).call().map_err(io::Error::other)
                        .and_then(|answer| receive(answer.into_body().into_reader(), &file, &release, &got))
                        .and_then(|()| unpack(&file, &install.update("new")));
                    Some(Event::Fetched(done))
                });
            }
            Phase::Ready(release) if busy => {
                self.phase = Phase::Ready(release);
                return Some(Outcome::Say("Close DCUO and stop your server or recording first.".into()));
            }
            Phase::Ready(release) => {
                let install = self.install.clone()?;
                self.phase = Phase::Swapping(release);
                self.background(ctx, move || {
                    let started = install.swap().and_then(|()| {
                        Command::new(install.0.join(PROGRAM)).current_dir(&install.0)
                            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()
                            .inspect_err(|_| drop(install.restore()))
                    });
                    Some(Event::Started(started))
                });
            }
            other => self.phase = other,
        }
        None
    }

    /// Call every frame.
    pub fn step(&mut self, ctx: &Context, busy: bool) -> Option<Outcome> {
        self.frames = self.frames.saturating_add(1);
        // The third frame proves the window opened and drew something.
        if self.frames <= 3 {
            ctx.request_repaint();
        }
        if let Some(install) = self.install.clone().filter(|i| self.frames == 3 && i.0.join(".update").is_dir()) {
            let _ = fs::write(install.update("started"), "");
            self.background(ctx, move || install.finish().ok().flatten().map(Event::Kept));
        }
        while let Ok(event) = self.events.1.try_recv() {
            match (event, std::mem::replace(&mut self.phase, Phase::Quiet)) {
                (Event::Found(release), Phase::Quiet) => self.phase = Phase::Available(release),
                (Event::Fetched(Ok(())), Phase::Fetching(release, _)) => {
                    self.phase = Phase::Ready(release);
                    if let Some(outcome) = self.press(ctx, busy) {
                        return Some(outcome);
                    }
                }
                (Event::Fetched(Err(e)), Phase::Fetching(release, _)) => {
                    self.phase = Phase::Available(release);
                    return Some(Outcome::Say(format!("Couldn't get the update. {e}")));
                }
                (Event::Started(Ok(child)), Phase::Swapping(release)) => self.phase = Phase::Starting(release, child, Instant::now()),
                (Event::Started(Err(e)), Phase::Swapping(release)) => {
                    self.phase = Phase::Available(release);
                    return Some(Outcome::Say(format!("Couldn't install the update, so nothing changed. {e}")));
                }
                (Event::Kept(name), phase) => {
                    self.phase = phase;
                    return Some(Outcome::Say(format!("Updated to {VERSION}. You had changed the server, so your copy is in the {name} folder.")));
                }
                (_, phase) => self.phase = phase,
            }
        }
        match &mut self.phase {
            Phase::Fetching(..) => ctx.request_repaint_after(Duration::from_millis(150)),
            Phase::Starting(release, child, since) => {
                ctx.request_repaint_after(Duration::from_millis(150));
                let install = self.install.as_ref()?;
                // Its cleaning up may already have taken the note away again.
                if install.update("started").is_file() || !install.update("names").is_file() {
                    return Some(Outcome::Close);
                }
                if since.elapsed() > PATIENCE || !matches!(child.try_wait(), Ok(None)) {
                    let _ = child.kill();
                    let _ = child.wait();
                    let text = match install.restore() {
                        Ok(()) => format!("{} didn't open, so you're still on {VERSION}.", release.tag),
                        Err(e) => format!("{} didn't open, and going back failed: {e} Download the app again.", release.tag),
                    };
                    self.phase = Phase::Quiet;
                    return Some(Outcome::Say(text));
                }
            }
            _ => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let at = env::temp_dir().join(format!("dcuo-update-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&at);
            fs::create_dir_all(&at).unwrap();
            Self(at)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn put(at: &Path, files: &[(&str, &str)]) {
        for (name, text) in files {
            fs::create_dir_all(at.join(name).parent().unwrap()).unwrap();
            fs::write(at.join(name), text).unwrap();
        }
    }

    fn read(at: &Path) -> String {
        fs::read_to_string(at).unwrap_or_else(|_| "-".into())
    }

    fn sha(text: &str) -> String {
        Sha256::digest(text).iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn versions_are_numbers_not_text() {
        assert!(version("v0.10.0") > version("v0.9.9"));
        for bad in ["data-1", "v1.2", "v1.2.3.4", "v1.2.x", "1.2.3", "v1.+2.3", "v1.2.3-beta", "v1.2.3/../x"] {
            assert_eq!(version(bad), None, "{bad}");
        }
        assert!(version(VERSION).is_some());
    }

    #[test]
    fn picks_the_newest_release_that_can_be_checked() {
        let entry = |tag: &str, flags: &str, digest: &str| format!(
            r#"{{"tag_name":"{tag}","draft":false,"prerelease":false{flags},"assets":[{{"name":"other.gz","size":1,"digest":null}},{{"name":"{ASSET}","size":9,"digest":{digest}}}]}}"#).replacen(r#""draft":false,"#, if flags.contains("draft") { "" } else { r#""draft":false,"# }, 1);
        let good = format!(r#""sha256:{}""#, sha("x"));
        let pick = |list: &[String]| newest(format!("[{}]", list.join(",")).as_bytes(), "v0.2.1").unwrap().map(|r| r.tag);
        let list = [entry("data-2", "", &good), entry("v0.2.9", "", &good), entry("v0.3.0", "", &good), entry("v0.2.1", "", &good)];
        assert_eq!(pick(&list).as_deref(), Some("v0.3.0"));
        assert_eq!(pick(&[entry("v0.2.1", "", &good), entry("v0.2.0", "", &good)]), None);
        assert_eq!(pick(&[entry("v0.4.0", r#","draft":true"#, &good)]), None);
        for digest in ["null", r#""md5:00""#, r#""sha256:12""#] {
            assert_eq!(pick(&[entry("v0.4.0", "", digest)]), None, "{digest}");
        }
    }

    #[test]
    fn a_download_must_match_its_fingerprint() {
        let f = Folder::new("digest");
        let get = |data: &str, size: u64, sum: &str| {
            receive(data.as_bytes(), &f.0.join("a"), &Release { tag: "v1.0.0".into(), size, sha256: sha(sum) }, &AtomicU64::new(0))
        };
        assert!(get("hello", 5, "hello").is_ok());
        assert!(get("hellO", 5, "hello").is_err());
        assert!(get("hell", 5, "hello").is_err());
        assert!(get("hello and more", 5, "hello").is_err());
    }

    #[test]
    fn paths_that_leave_the_folder_are_refused() {
        assert_eq!(place(Path::new("top/server/a.py")).unwrap(), Some("server/a.py".into()));
        assert_eq!(place(Path::new("top")).unwrap(), None);
        for bad in ["top/../x", "/etc/x", "../x", "top/a\\..\\x", "top/c:x"] {
            assert!(place(Path::new(bad)).is_err(), "{bad}");
        }
        let link = |at: &str, to: &str| stays_inside(Path::new(at), Path::new(to));
        assert!(link("python/bin/python3", "python3.13") && link("python/bin/x", "../lib/x"));
        assert!(!link("python/bin/x", "../../../x") && !link("x", "../x") && !link("a/x", "/etc") && !link("a/x", "b/../../.."));
    }

    #[cfg(unix)]
    fn tarball(at: &Path, entries: &[(&str, Result<&str, &str>)]) {
        let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(File::create(at).unwrap(), flate2::Compression::fast()));
        for (name, what) in entries {
            let mut h = tar::Header::new_gnu();
            // Written by hand, because the library itself refuses to make bad names.
            h.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
            h.set_mode(0o755);
            match what {
                Ok(text) => {
                    h.set_size(text.len() as u64);
                    h.set_cksum();
                    tar.append(&h, text.as_bytes()).unwrap();
                }
                Err(target) => {
                    h.set_entry_type(tar::EntryType::Symlink);
                    h.set_size(0);
                    h.as_old_mut().linkname[..target.len()].copy_from_slice(target.as_bytes());
                    h.set_cksum();
                    tar.append(&h, &[][..]).unwrap();
                }
            }
        }
        tar.into_inner().unwrap().finish().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn unpacks_a_folder_and_nothing_outside_it() {
        let f = Folder::new("tar");
        let (file, to) = (f.0.join("a.tar.gz"), f.0.join("in/new"));
        let good = [("top/dcuo-rebirth", Ok("new")), ("top/server/world/zones.json", Ok("s")), ("top/licenses/a.txt", Ok("p")), ("top/licenses/b.txt", Err("a.txt"))];
        tarball(&file, &good);
        unpack(&file, &to).unwrap();
        assert_eq!((read(&to.join("dcuo-rebirth")), read(&to.join("licenses/b.txt"))), ("new".into(), "p".into()));
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(to.join("dcuo-rebirth")).unwrap().permissions().mode() & 0o111, 0o111);
        for bad in [&[("top/../../out", Ok("x"))][..], &[("top/l", Err("../.."))], &[("top/a/l", Err("..")), ("top/a/l/out", Ok("x"))], &[("top/server/world/zones.json", Ok("x"))]] {
            fs::remove_dir_all(&to).unwrap();
            tarball(&file, bad);
            assert!(unpack(&file, &to).is_err(), "{bad:?}");
            assert!(!f.0.join("out").exists() && !f.0.join("in/out").exists());
        }
    }

    #[test]
    fn unpacks_a_zip() {
        let f = Folder::new("zip");
        let (file, to) = (f.0.join("a.zip"), f.0.join("new"));
        let pack = |names: &[&str]| {
            let mut zip = zip::ZipWriter::new(File::create(&file).unwrap());
            for name in names {
                zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
                zip.write_all(b"text").unwrap();
            }
            zip.finish().unwrap();
        };
        let program = format!("top/{PROGRAM}");
        pack(&[&program, "top/server/world/zones.json"]);
        unpack(&file, &to).unwrap();
        assert_eq!(read(&to.join("server/world/zones.json")), "text");
        fs::remove_dir_all(&to).unwrap();
        pack(&[&program, "top/server/world/zones.json", "top/../../out"]);
        assert!(unpack(&file, &to).is_err());
    }

    /// An installed old version, and a new one waiting.
    fn ready(name: &str) -> (Folder, Install) {
        let f = Folder::new(name);
        let install = Install(f.0.clone());
        put(&f.0, &[(PROGRAM, "old"), ("server/world/zones.json", "old"), ("notes.txt", "mine")]);
        fs::write(f.0.join(PACKED), format!("{} *server/world/zones.json\n", sha("old"))).unwrap();
        install.begin().unwrap();
        put(&install.update("new"), &[(PROGRAM, "new"), ("server/world/zones.json", "new"), ("ingame.dll", "new"), (PACKED, "x")]);
        (f, install)
    }

    fn state(f: &Folder) -> [String; 4] {
        [PROGRAM, "server/world/zones.json", "ingame.dll", "notes.txt"].map(|n| read(&f.0.join(n)))
    }

    #[test]
    fn swaps_and_goes_back() {
        let (f, install) = ready("swap");
        install.swap().unwrap();
        assert_eq!(state(&f), ["new", "new", "new", "mine"]);
        assert!(!install.half_done());
        install.restore().unwrap();
        assert_eq!(state(&f), ["old", "old", "-", "mine"]);
        install.swap().unwrap();
        put(&f.0, &[("python/bin/python3", "old"), ("python/lib/x", "old")]);
        assert_eq!(install.finish().unwrap(), None);
        assert_eq!(state(&f), ["new", "new", "new", "mine"]);
        assert!(!f.0.join(".update").exists() && !f.0.join("python").exists(), "the old version's Python goes with it");
    }

    #[test]
    fn a_swap_that_breaks_off_is_undone() {
        let (f, install) = ready("broken");
        // The power goes out with only the server moved.
        fs::create_dir(install.update("old")).unwrap();
        fs::write(install.update("names"), serde_json::to_vec(&["server", "ingame.dll", PACKED, PROGRAM]).unwrap()).unwrap();
        fs::rename(f.0.join("server"), install.update("old/server")).unwrap();
        assert!(install.half_done());
        install.restore().unwrap();
        assert_eq!(state(&f), ["old", "old", "-", "mine"]);
        // Something in the way: a folder that can't be moved over.
        put(&install.update("old"), &[("server/blocks", "x")]);
        assert!(install.swap().is_err());
        assert_eq!(read(&f.0.join(PROGRAM)), "old");
    }

    #[test]
    fn a_modded_server_is_kept() {
        let (f, install) = ready("mod");
        put(&f.0, &[("server/world/zones.json", "my mod"), ("my-server/x", "earlier")]);
        install.swap().unwrap();
        assert_eq!(install.finish().unwrap().as_deref(), Some("my-server-2"));
        assert_eq!((read(&f.0.join("my-server-2/world/zones.json")), read(&f.0.join("server/world/zones.json"))), ("my mod".into(), "new".into()));
    }

    #[test]
    fn nothing_is_replaced_while_the_game_or_server_runs() {
        let (f, install) = ready("busy");
        let release = Release { tag: "v9.0.0".into(), size: 1, sha256: sha("x") };
        let mut updater = Updater { install: Some(install), phase: Phase::Fetching(release, Default::default()), frames: 9, events: channel() };
        updater.events.0.send(Event::Fetched(Ok(()))).unwrap();
        assert!(matches!(updater.step(&Context::default(), true), Some(Outcome::Say(_))));
        assert!(matches!(updater.press(&Context::default(), true), Some(Outcome::Say(_))));
        assert!(updater.button().is_some_and(|(name, _, on)| name == "Install" && on));
        assert_eq!(state(&f), ["old", "old", "-", "mine"]);
    }
}
