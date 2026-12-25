//! The server on real sockets: what `dcuo-server up` runs after the world is loaded.
use crate::host::{self, Host, Who};
use crate::version::Version;
use crate::{news, replay};
use dcuo_net::cipher::Cipher;
use std::collections::HashMap;
use std::io::{IsTerminal, Read, Write};
use std::net::UdpSocket;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Every part of the server, each behind its own ports.
pub trait World {
    /// The ports, in the order their parts take their turn.
    fn ports(&self) -> Vec<u16>;
    /// One thing that happens: `join`, `in`, `left` or `tick`.
    fn step(&mut self, what: &str, port: u16, game: u32, message: &[u8], out: &mut replay::Out);
    /// After a step broke off in the middle: drops what it had half written.
    fn recover(&mut self);
}

/// How often the rules take a turn of their own.
const TURN: Duration = Duration::from_millis(100);

/// Between the sockets, which know addresses, and the rules, which know each game by a number.
struct Bridge<W> {
    world: W,
    ports: Vec<u16>,
    numbers: HashMap<Who, u32>,
    games: HashMap<(u16, u32), Who>,
    last: u32,
    next: Instant,
    /// When the player was last told that something broke.
    told: Option<Instant>,
    /// The game the player has. The rules only know October's messages.
    version: Version,
    /// For checking this server: a folder where every message both ways is written down (DCUO_TAP).
    tap: Option<PathBuf>,
    start: Instant,
}

impl<W: World> Bridge<W> {
    /// One line per message: seconds, whose game, which way (join, left, in, out), the message as the rules see it.
    fn tap(&self, who: Who, way: &str, message: &[u8]) {
        let Some(folder) = &self.tap else { return };
        let hex: String = message.iter().map(|byte| format!("{byte:02x}")).collect();
        if let Ok(mut file) = std::fs::OpenOptions::new().append(true).create(true).open(folder.join(format!("{}.txt", who.0))) {
            let _ = writeln!(file, "{:.4} {} {way} {hex}", self.start.elapsed().as_secs_f64(), who.1.port());
        }
    }

    fn step(&mut self, what: &str, port: u16, game: u32, message: &[u8], out: &mut host::Out) {
        let mut answers = replay::Out::new();
        // A mistake in one rule must not end the game for the player. What went wrong is in the log already.
        let world = &mut self.world;
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| world.step(what, port, game, message, &mut answers))).is_err() {
            self.world.recover();
            // The same thing breaking on every turn is one piece of news.
            if self.told.is_none_or(|told| told.elapsed() >= Duration::from_secs(60)) {
                self.told = Some(Instant::now());
                news::say("Something broke while running the game. Details are in the full log.");
            }
        }
        for (port, game, answer) in answers {
            let Some(&who) = self.games.get(&(port, game)) else { continue };
            self.tap(who, "out", &answer);
            out.extend(self.version.outgoing(answer).map(|answer| (who, answer)));
        }
    }
}

impl<W: World> host::Rules for Bridge<W> {
    fn joined(&mut self, who: Who, _: Instant, out: &mut host::Out) {
        self.last += 1;
        self.numbers.insert(who, self.last);
        self.games.insert((who.0, self.last), who);
        self.tap(who, "join", &[]);
        self.step("join", who.0, self.last, &[], out);
    }

    fn said(&mut self, who: Who, message: &[u8], _: Instant, out: &mut host::Out) {
        if let Some(&game) = self.numbers.get(&who) {
            let mut message = message.to_vec();
            self.version.incoming(&mut message);
            self.tap(who, "in", &message);
            self.step("in", who.0, game, &message, out);
        }
    }

    fn tick(&mut self, now: Instant, out: &mut host::Out) {
        if now < self.next {
            return;
        }
        // After a pause go on from now instead of catching up.
        self.next = (self.next + TURN).max(now);
        for port in self.ports.clone() {
            self.step("tick", port, 0, &[], out);
        }
    }

    fn left(&mut self, who: Who) {
        if let Some(game) = self.numbers.remove(&who) {
            self.tap(who, "left", &[]);
            self.step("left", who.0, game, &[], &mut host::Out::new());
            self.games.remove(&(who.0, game));
        }
    }
}

/// Waits until no other server has the first port: one that was just stopped may need a moment to be gone.
pub fn alone() -> Result<(), String> {
    for _ in 0..30 {
        if UdpSocket::bind(("127.0.0.1", crate::login::PORTS[0])).is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err("Another server is already running on this PC.".into())
}

/// The key of the game's messages and which game it is, from the player's own copy of the game. The key is never
/// written anywhere.
pub fn game() -> Result<(Cipher, Version), String> {
    let path = std::env::var_os("DCUO_GAME_EXE").ok_or("The server needs to know where your DCGAME.EXE is (DCUO_GAME_EXE).")?;
    let exe = std::fs::read(&path).map_err(|e| format!("Your DCGAME.EXE can't be read: {e}"))?;
    let cipher = Cipher::from_game(&exe).ok_or("This DCGAME.EXE is not a version the server knows.")?;
    Ok((cipher, Version::of(&exe)))
}

/// Runs until the program that started this one is gone, or the window is closed.
pub fn run<W: World>(world: W, (cipher, version): (Cipher, Version), lan: bool) -> Result<(), String> {
    let ports = world.ports();
    let mut sockets = Vec::new();
    for &port in &ports {
        let socket = UdpSocket::bind((if lan { "0.0.0.0" } else { "127.0.0.1" }, port)).map_err(|e| format!("Port {port} can't be opened: {e}"))?;
        sockets.push((port, socket));
    }
    let stop = Arc::new(AtomicBool::new(false));
    if !std::io::stdin().is_terminal() {
        // Whoever started the server holds its input open. When that closes, they are gone.
        let stop = stop.clone();
        std::thread::spawn(move || {
            let _ = std::io::stdin().lock().read_to_end(&mut Vec::new());
            stop.store(true, Relaxed);
        });
    }
    news::say("Your server is online.");
    println!("READY");
    let bridge = Bridge { world, ports, numbers: HashMap::new(), games: HashMap::new(), last: 0, next: Instant::now(), told: None, version, tap: std::env::var_os("DCUO_TAP").map(PathBuf::from), start: Instant::now() };
    host::run(Host::new(cipher, bridge), sockets, &stop).map(drop).map_err(|e| format!("The network stopped working: {e}"))
}

/// This computer's address on the home network. Nothing is sent: connecting only picks a route.
pub fn lan_address() -> Option<String> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("10.255.255.255:9").ok()?;
    Some(socket.local_addr().ok()?.ip().to_string())
}
