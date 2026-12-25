//! dcuo-server: the private server as one program.
//!
//!     dcuo-server up [--lan] [--hope] --players FILE --world DIR     the server; the game's program is named by DCUO_GAME_EXE
//!     dcuo-server characters [normal|restart|copy|delete SLOT]       what the launcher shows of the heroes
//!     dcuo-server lockstep --players FILE --world DIR [--hope]
//!
//! lockstep is for checking this server against the Python one it was ported from: it has no network and no clock of its
//! own. Every line on its input is one thing that happens (`STEP TIME join|in|left|tick PORT [GAME [HEX]]`), and it answers
//! with what it would send (`out PORT GAME HEX`) and `done`.
use server::area::{self, Area};
use server::game::{self, Game};
use server::login::{self, Login};
use server::replay::{self, Out, Server};
use server::store::{No, Store};
use server::{characters, clock, data, news, up};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::rc::Rc;

struct Args {
    players: PathBuf,
    hope: bool,
    /// Other computers at home may join.
    lan: bool,
    /// What comes after the command: `characters restart 2`.
    words: Vec<String>,
}

/// Every part of the server. Each has its own ports.
struct Parts {
    store: Rc<Store>,
    login: Server<Login>,
    game: Server<Game>,
    areas: Vec<(u16, Server<Area>)>,
}

impl Parts {
    /// `address`: where the game finds this server.
    fn new(args: &Args, address: &str) -> Result<Self, String> {
        let store = Rc::new(Store::open(&args.players).map_err(|e| format!("The player file can't be opened: {e}"))?);
        let (session, recorded) = replay::load("baked/login.bin.gz");
        let rules = Login::new(store.clone(), &recorded, args.hope, (address.into(), game::PORT));
        let login = Server::new(session, recorded, rules);
        let (session, recorded) = replay::load("baked/game.bin.gz");
        let areas = area::servers(&store);
        Ok(Self { login, game: Server::new(session, recorded, Game::new(store.clone(), address)), areas, store })
    }

    fn step(&mut self, what: &str, port: u16, game: u32, message: &[u8], out: &mut Out) {
        if port == game::PORT {
            match what {
                "join" => self.game.join(port, game),
                "left" => self.game.left(port, game),
                "in" => self.game.said(port, game, message, out),
                _ => self.game.tick(out),
            }
        }
        if let Some((_, area)) = self.areas.iter_mut().find(|area| area.0 == port) {
            match what {
                "join" => area.join(port, game),
                "left" => area.left(port, game),
                "in" => area.said(port, game, message, out),
                _ => area.tick(out),
            }
        }
        if !login::PORTS.contains(&port) {
            return;
        }
        match what {
            "join" => self.login.join(port, game),
            "left" => self.login.left(port, game),
            "in" => self.login.said(port, game, message, out),
            // The four login ports are one server here; the first one's tick is everybody's.
            "tick" if port == login::PORTS[0] => self.login.tick(out),
            _ => {}
        }
    }
}

impl up::World for Parts {
    fn ports(&self) -> Vec<u16> {
        login::PORTS.into_iter().chain([game::PORT]).chain(self.areas.iter().map(|area| area.0)).collect()
    }

    fn step(&mut self, what: &str, port: u16, game: u32, message: &[u8], out: &mut Out) {
        Parts::step(self, what, port, game, message, out);
    }

    fn recover(&mut self) {
        self.store.recover();
    }
}

/// The server for the game to connect to.
fn online(args: &Args) -> Result<(), String> {
    news::timed();
    // The world is loaded before anybody plays. If a file is missing or broken, that is why the server can't start.
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        if let Some(why) = panic.payload().downcast_ref::<String>() {
            println!("{why}");
        }
        usual(panic);
    }));
    up::alone()?;
    let game = up::game()?;
    if let Some(folder) = args.players.parent().filter(|folder| !folder.as_os_str().is_empty()) {
        std::fs::create_dir_all(folder).map_err(|e| format!("The folder for the player file can't be made: {e}"))?;
    }
    news::say("Loading the world.");
    let address = if args.lan { up::lan_address().ok_or("This computer has no address on a home network.")? } else { "127.0.0.1".into() };
    let mut parts = Parts::new(args, &address)?;
    if let Some(tap) = std::env::var_os("DCUO_TAP") {
        // What the written down messages start from.
        parts.store.copy(&PathBuf::from(tap).join("players.sqlite3")).map_err(|e| format!("DCUO_TAP: {e}"))?;
    }
    if let Err(why) = parts.game.rules.menu.open() {
        // The game is playable without it.
        eprintln!("The developer menu's port can't be opened: {why}");
    }
    up::run(parts, game, args.lan)
}

fn lockstep(args: &Args) -> Result<(), String> {
    let mut parts = Parts::new(args, "127.0.0.1")?;
    let (stdin, mut stdout) = (std::io::stdin().lock(), std::io::stdout().lock());
    let _ = writeln!(stdout, "ready");
    let _ = stdout.flush();
    for line in stdin.lines() {
        let line = line.map_err(|e| e.to_string())?;
        let mut words = line.split_whitespace();
        let mut next = || words.next().unwrap_or("");
        let (step, now, what, port, game, message) = (next().parse().unwrap_or(0), next().parse().unwrap_or(0.), next(), next().parse().unwrap_or(0), next().parse().unwrap_or(0), data::hex(next()));
        clock::fix(now, step);
        let mut out = Out::new();
        parts.step(what, port, game, &message, &mut out);
        for (port, game, answer) in out {
            let hex: String = answer.iter().map(|b| format!("{b:02x}")).collect();
            let _ = writeln!(stdout, "out {port} {game} {hex}");
        }
        let _ = writeln!(stdout, "done");
        let _ = stdout.flush();
    }
    Ok(())
}

/// What the launcher asks for: the list, or one change to a hero. Always answers with the list.
fn heroes(args: &Args) -> Result<(), String> {
    if !args.players.exists() {
        println!("[]");
        return Ok(());
    }
    let store = Rc::new(Store::open(&args.players).map_err(|e| format!("The player file can't be opened: {e}"))?);
    if let Some(change) = args.words.first() {
        let slot = args.words.get(1).and_then(|slot| slot.parse().ok()).ok_or("which character?")?;
        match change.as_str() {
            "normal" => characters::back_to_normal(&store, slot),
            "restart" => characters::start_over(&store, slot),
            "copy" => characters::copy(&store, slot).map(drop),
            "delete" => store.delete(slot),
            _ => return Err("characters [normal|restart|copy|delete SLOT]".into()),
        }.map_err(|why| match why {
            No::Other(why) => why.to_owned(),
            other => format!("{other:?}"),
        })?;
    }
    println!("{}", characters::describe(&store));
    Ok(())
}

fn main() {
    let mut words = std::env::args().skip(1);
    let command = words.next().unwrap_or_default();
    // Hope is off in the download. Whoever works on it turns it on for everything they start with DCUO_HOPE_POWER=1.
    let hope = std::env::var("DCUO_HOPE_POWER").is_ok_and(|on| on == "1");
    let mut args = Args { players: PathBuf::from("players.sqlite3"), hope, lan: false, words: Vec::new() };
    while let Some(word) = words.next() {
        match word.as_str() {
            "--players" => args.players = words.next().map(PathBuf::from).unwrap_or(args.players),
            "--world" => data::set_folder(words.next().map(PathBuf::from).unwrap_or_default()),
            "--hope" => args.hope = true,
            "--lan" => args.lan = true,
            // Lockstep: the moment the world is loaded at, so nothing in it reads the real clock.
            "--start" => clock::fix(words.next().and_then(|start| start.parse().ok()).unwrap_or(0.), 0),
            other if other.starts_with("--") => eprintln!("dcuo-server: don't know {other}"),
            other => args.words.push(other.to_owned()),
        }
    }
    let done = match command.as_str() {
        "up" => online(&args),
        "lockstep" => lockstep(&args),
        "characters" => heroes(&args),
        _ => Err("dcuo-server up|characters|lockstep --players FILE --world DIR [--lan] [--hope]".into()),
    };
    if let Err(why) = done {
        // Whoever started the server reads its last words there.
        if command == "up" {
            println!("{why}");
        } else {
            eprintln!("{why}");
        }
        std::process::exit(1);
    }
}
