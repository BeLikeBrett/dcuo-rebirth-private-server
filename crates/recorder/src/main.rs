//! The recorder for a terminal: `dcuo-record`. Does the same as the Record page of the launcher.
mod screen;

use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::terminal;
use recorder::capture::{self, Ask};
use recorder::live::{Stage, Tally};
use recorder::session::{self, Phase, Report, Session, SEND_PAGE};
use recorder::locate;
use screen::{logo, mix, Color, Screen, BLUE, CYAN, DIM, GOLD, GREEN, INK, LOGO, RED, SOFT, WHITE};
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const WIDE: usize = LOGO.0;
/// How often there is a new picture.
const PACE: Duration = Duration::from_millis(125);

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match words[..] {
        ["--capture", raw, signal] => capture::helper(Path::new(raw), Path::new(signal)),
        ["clean", input, output] => session::clean_file(Path::new(input), Path::new(output), None).map(|r| r.print()),
        [] => record(),
        _ => {
            println!("dcuo-record                 records DC Universe Online\ndcuo-record clean IN OUT    wipes everything private from a pcap file");
            Ok(())
        }
    };
    if let Err(e) = done {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

/// Puts the terminal back the way it was, whatever happens.
struct Full;

impl Full {
    fn enter() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        let full = Self;
        print!("\x1b[?1049h\x1b[?25l\x1b]0;DCUO Recorder\x07");
        io::stdout().flush()?;
        Ok(full)
    }

    fn leave() {
        print!("\x1b[0m\x1b[?2026l\x1b[?25h\x1b[?1049l");
        let _ = io::stdout().flush();
        let _ = terminal::disable_raw_mode();
    }
}

impl Drop for Full {
    fn drop(&mut self) {
        Self::leave();
    }
}

/// A line in the normal terminal: a sign, then what there is to say.
fn say(sign: char, color: Color, words: &str) {
    let mut s = Screen::new(words.chars().count() + 6, 1);
    s.text(2, 0, &sign.to_string(), color, true);
    s.text(4, 0, words, WHITE, false);
    let _ = io::stdout().write_all(&s.lines());
}

fn record() -> io::Result<()> {
    if !io::stdout().is_terminal() {
        return Err(io::Error::other("Run this in a terminal, it has a lot to show."));
    }
    // Windows only understands colors after it has been told to.
    #[cfg(windows)]
    let _ = crossterm::ansi_support::supports_ansi();
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |what| {
        Full::leave();
        before(what);
    }));

    let mut top = Screen::new(LOGO.0 + 4, LOGO.1 + 1);
    if terminal::size().is_ok_and(|(wide, _)| usize::from(wide) >= LOGO.0 + 4) {
        logo(&mut top, 2, 0);
    } else {
        top = Screen::new(30, 2);
        top.text(2, 0, "DC UNIVERSE REBIRTH", WHITE, true);
    }
    println!();
    io::stdout().write_all(&top.lines())?;

    let mut session = Session::new(Ask::Terminal, || {});
    session.game = locate::find();
    while session.game.is_none() {
        say('?', GOLD, "Can't find DCUO on this PC. Paste the folder it's in, or just hit Enter to quit:");
        let mut line = String::new();
        io::stdin().read_line(&mut line)?;
        let line = line.trim().trim_matches(['"', '\'']);
        if line.is_empty() {
            return Ok(());
        }
        session.game = locate::from_picked(Path::new(line));
    }
    say('\u{221a}', GREEN, "Found DCUO");

    if session::is_left_over() {
        say('\u{25cf}', GOLD, "Your last recording never got finished. Saving it first...");
        session.clean();
        while session.is_busy() {
            std::thread::sleep(PACE);
            session.step();
        }
        match (&session.phase, &session.message) {
            (Phase::Done(r), _) => say('\u{221a}', GREEN, &format!("Saved {}", home(&r.file))),
            (_, message) => say('x', RED, message.as_deref().unwrap_or("That didn't work.")),
        }
    }

    let mut saved: Vec<PathBuf> = Vec::new();
    let mut view = View::new();
    loop {
        if cfg!(windows) {
            say('\u{25cf}', GOLD, "Reading network traffic needs admin. Windows will ask you, hit Yes.");
        } else if !capture::may_ask_nothing() {
            say('\u{25cf}', GOLD, "Reading network traffic needs admin, so Linux wants your password.");
        }
        session.start();
        let begun = Instant::now();
        while matches!(&session.phase, Phase::Recording(r, _) if !r.is_listening()) && begun.elapsed() < Duration::from_secs(120) {
            std::thread::sleep(Duration::from_millis(100));
            session.step();
        }
        if !session.is_recording() {
            return Err(io::Error::other(format!("  x {}", session.message.as_deref().unwrap_or("That didn't work."))));
        }
        let again = {
            let _full = Full::enter()?;
            view.restart();
            view.run(&mut session)?
        };
        match &session.phase {
            Phase::Done(r) => {
                saved.push(r.file.clone());
                say('\u{221a}', GREEN, &format!("Saved {}", home(&r.file)));
            }
            _ => say('x', RED, session.message.as_deref().unwrap_or("Nothing was saved.")),
        }
        if !again {
            break;
        }
    }
    if !saved.is_empty() {
        say('\u{25ba}', CYAN, "Send it whenever you want. Drop the file in here:");
        println!("    {SEND_PAGE}");
    }
    println!();
    Ok(())
}

/// A path the way people write it.
fn home(path: &Path) -> String {
    let home = std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap_or_default();
    match path.strip_prefix(&home) {
        Ok(rest) if !home.is_empty() && !cfg!(windows) => format!("~/{}", rest.display()),
        _ => path.display().to_string(),
    }
}

fn clock(time: Duration) -> String {
    let s = time.as_secs();
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

fn grouped(n: usize) -> String {
    let digits = n.to_string();
    digits.char_indices().flat_map(|(i, c)| (i > 0 && (digits.len() - i).is_multiple_of(3)).then_some(',').into_iter().chain([c])).collect()
}

/// What the player wants to do.
enum Key {
    Stop,
    Send,
    Again,
}

struct View {
    begun: Instant,
    /// Whether DCUO is open, looked up away from the picture.
    open: Arc<AtomicBool>,
    was_open: bool,
    /// Traffic of each second, the newest last.
    traffic: Vec<u64>,
    counted: u64,
    second: Instant,
    /// Numbers that just went up light up for a moment.
    counts: [(usize, Option<Instant>); 6],
    /// What the last key did.
    note: Option<String>,
    stopping: bool,
}

impl View {
    fn new() -> Self {
        let open = Arc::new(AtomicBool::new(capture::game_is_open()));
        let to = open.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(3));
            to.store(capture::game_is_open(), Ordering::Relaxed);
        });
        Self { begun: Instant::now(), was_open: false, open, traffic: Vec::new(), counted: 0, second: Instant::now(), counts: Default::default(), note: None, stopping: false }
    }

    fn restart(&mut self) {
        let open = self.open.clone();
        let was_open = open.load(Ordering::Relaxed);
        *self = Self { begun: Instant::now(), was_open, open, traffic: Vec::new(), counted: 0, second: Instant::now(), counts: Default::default(), note: None, stopping: false };
    }

    /// Until the recording is saved and the player is done with it. True to record another one.
    fn run(&mut self, session: &mut Session) -> io::Result<bool> {
        let mut screen = Screen::new(0, 0);
        loop {
            session.step();
            self.count(session);
            let (wide, high) = terminal::size()?;
            if (screen.wide, screen.high) != (usize::from(wide), usize::from(high)) {
                screen = Screen::new(usize::from(wide), usize::from(high));
            }
            screen.clear();
            self.draw(&mut screen, session);
            screen.show(&mut io::stdout().lock())?;
            let next = Instant::now() + PACE;
            while let Some(key) = key(next.saturating_duration_since(Instant::now()))? {
                match (key, &session.phase) {
                    (Key::Stop, Phase::Recording(..)) => {
                        self.stopping = true;
                        session.stop();
                    }
                    (Key::Stop, Phase::Cleaning(_)) => {}
                    (Key::Stop, _) => return Ok(false),
                    (Key::Again, Phase::Done(_) | Phase::Ready) => return Ok(true),
                    (Key::Send, Phase::Done(r)) => {
                        let shown = r.file.parent().is_some_and(|f| session::open(f.as_os_str())) && session::open(SEND_PAGE.as_ref());
                        self.note = Some(if shown { "Drop the file into the GitHub page that just opened. Thanks!" } else { "Couldn't open your browser. The link is below." }.into());
                    }
                    _ => {}
                }
            }
        }
    }

    fn count(&mut self, session: &Session) {
        if let Phase::Recording(r, _) = &session.phase {
            if self.second.elapsed() >= Duration::from_secs(1) {
                self.second += Duration::from_secs(1);
                let now = r.traffic();
                self.traffic.push(now.saturating_sub(self.counted));
                self.counted = now;
                if self.traffic.len() > 400 {
                    self.traffic.drain(..200);
                }
            }
        }
        if let Some(live) = &session.live {
            for (seen, (_, now)) in self.counts.iter_mut().zip(live.tally.counts()) {
                if now > seen.0 {
                    *seen = (now, Some(Instant::now()));
                }
            }
        }
    }

    fn draw(&self, s: &mut Screen, session: &Session) {
        let (wide, high) = (s.wide.saturating_sub(4).min(WIDE), s.high);
        let x = ((s.wide - wide.min(s.wide)) / 2) as i32;
        let big = wide >= LOGO.0 && high >= 23;
        let mut y = ((high as i32 - 23) / 2).max(0);
        if big {
            logo(s, x + (wide - LOGO.0) as i32 / 2, y);
            y += LOGO.1 as i32 + 1;
        } else {
            s.short(x, y, wide, "DC UNIVERSE REBIRTH", WHITE, true);
            y += if high >= 20 { 2 } else { 1 };
        }
        match &session.phase {
            Phase::Recording(r, since) => self.recording(s, x, y, wide, session, r.traffic(), since.elapsed()),
            Phase::Cleaning(_) => self.wiping(s, x, y, wide),
            Phase::Done(r) => self.done(s, x, y, wide, r),
            Phase::Ready => {
                s.text(x, y, "Nothing saved", RED, true);
                paragraph(s, x, y + 2, wide, session.message.as_deref().unwrap_or("Something went wrong."), WHITE);
                keys(s, x, y + 5, wide, &[("R", "Try again"), ("Q", "Quit")]);
            }
        }
    }

    fn time(&self) -> f32 {
        self.begun.elapsed().as_secs_f32()
    }

    fn spinner(&self) -> char {
        ['|', '/', '-', '\\'][(self.time() * 8.0) as usize % 4]
    }

    #[allow(clippy::too_many_arguments)]
    fn recording(&self, s: &mut Screen, x: i32, mut y: i32, wide: usize, session: &Session, bytes: u64, since: Duration) {
        let end = x + wide as i32;
        let low = s.high as i32 - y < 16;
        let beat = 0.5 + 0.5 * (self.time() * 3.2).sin();
        s.text(x, y, "\u{25cf}", mix(mix(RED, INK, 0.55), RED, beat), true);
        let at = s.text(x + 2, y, if self.stopping { "STOPPING" } else { "RECORDING" }, WHITE, true);
        s.text(at + 2, y, &clock(since), CYAN, true);
        let size = format!("{:.1} MB", bytes as f64 / 1e6);
        s.text(end - size.len() as i32, y, &size, SOFT, false);
        y += 1;
        // One column for each second, as high as there was traffic.
        let rows = if low { 1 } else { 3 };
        let last = &self.traffic[self.traffic.len().saturating_sub(wide)..];
        let most = last.iter().copied().max().unwrap_or(0).max(20_000) as f32;
        for i in 0..wide {
            let dots = rows * 2;
            let n = (i + last.len()).checked_sub(wide).map_or(0, |i| last[i]);
            let high = if n == 0 { 0 } else { 1 + ((n as f32 / most).sqrt() * (dots - 1) as f32).round() as i32 };
            for d in 0..dots {
                let color = if d < high { mix(mix(GREEN, INK, 0.45), GREEN, d as f32 / (dots - 1).max(1) as f32) } else if d == 0 { mix(DIM, INK, 0.5) } else { continue };
                s.dot(x + i as i32, 2 * (y + rows) - 1 - d, color);
            }
        }
        y += rows + 1;

        // How far the player is, and at its right what has been caught.
        let live = session.live.as_ref();
        let late = live.is_some_and(|l| l.is_late());
        let (open, stage) = (self.open.load(Ordering::Relaxed), live.filter(|_| !late).map_or(Stage::Nothing, |l| l.stage));
        let inside = stage == Stage::World;
        let place = live.and_then(|l| l.tally.here.clone());
        let mut steps: Vec<(bool, String)> = vec![(true, "Listening to DCUO only".into())];
        if late {
            steps.push((false, "Close and reopen DCUO".into()));
        } else {
            steps.push((open || stage > Stage::Nothing, if open || stage > Stage::Nothing { "DCUO is open" } else { "Open DCUO like always" }.into()));
        }
        if live.is_some() {
            steps.push((stage >= Stage::Login, if stage >= Stage::Login { "Logged in" } else { "Log in" }.into()));
            steps.push((inside, if inside { "In the game" } else { "Pick your character" }.into()));
        } else {
            steps.push((false, "Play as long as you want".into()));
        }
        let split = if wide >= 66 { 27 } else { wide as i32 };
        let now = steps.iter().position(|(done, _)| !done);
        for (i, (done, words)) in steps.iter().enumerate() {
            let (sign, color, ink) = if *done { ('\u{221a}', GREEN, WHITE) } else if now == Some(i) { (self.spinner(), GOLD, WHITE) } else { ('\u{25cb}', DIM, SOFT) };
            s.text(x, y + i as i32, &sign.to_string(), color, true);
            s.short(x + 2, y + i as i32, split as usize - 3, words, ink, now == Some(i));
        }
        if split < wide as i32 {
            let left = x + split;
            if let Some(live) = live {
                self.caught(s, left, y, wide - split as usize, &live.tally);
            } else {
                paragraph(s, left, y, wide - split as usize, "Windows hands the traffic over when you stop. That's when you see what you caught.", SOFT);
            }
        }
        y += steps.len() as i32 + if low { 0 } else { 1 };
        if late {
            s.short(x, y, wide, "You were already in the game, so the start is missing.", GOLD, false);
        } else if self.was_open && open && stage == Stage::Nothing {
            // Maybe they are still at the character list, which is early enough.
            s.short(x, y, wide, "Already in the game? Then close DCUO and open it again.", SOFT, false);
        } else if let (true, Some(place)) = (inside, place) {
            let at = s.text(x, y, "You're in ", SOFT, false);
            s.short(at, y, wide - 10, &place, WHITE, true);
        } else if !inside {
            s.short(x, y, wide, "Play like normal. Story, alerts, raids, dailies: all of it helps.", SOFT, false);
        }
        y += if low { 1 } else { 2 };
        keys(s, x, y, wide, &[("Q", "Stop and save")]);
        s.short(x, y + if low { 1 } else { 2 }, wide, "Your login, chat and every player name get wiped before it's saved.", DIM, false);
    }

    /// The six counters, in two columns.
    fn caught(&self, s: &mut Screen, x: i32, y: i32, wide: usize, tally: &Tally) {
        let column = wide as i32 / 2;
        for (i, (name, n)) in tally.counts().into_iter().enumerate() {
            let (cx, cy) = (x + column * (i as i32 / 3), y + i as i32 % 3);
            let fresh = self.counts[i].1.map_or(0.0, |t| 1.0 - t.elapsed().as_secs_f32() / 0.9);
            let number = grouped(n);
            let color = if n == 0 { DIM } else { mix(GOLD, WHITE, fresh) };
            s.text(cx + 6 - number.len() as i32, cy, &number, color, n > 0);
            s.short(cx + 7, cy, (column - 8).max(4) as usize, name, if n == 0 { DIM } else { SOFT }, false);
        }
    }

    fn wiping(&self, s: &mut Screen, x: i32, y: i32, wide: usize) {
        s.text(x, y, &self.spinner().to_string(), GOLD, true);
        s.text(x + 2, y, "WIPING YOUR INFO", WHITE, true);
        // Something light that runs back and forth: nobody knows how long this takes.
        let at = (self.time() * 0.9).sin() * 0.5 + 0.5;
        for i in 0..wide {
            let near = 1.0 - ((i as f32 / wide as f32 - at).abs() * 9.0).min(1.0);
            for d in 0..2 {
                s.dot(x + i as i32, 2 * (y + 2) + d, mix(mix(BLUE, INK, 0.6), CYAN, near));
            }
        }
        paragraph(s, x, y + 4, wide, "Login, chat, mail, friends, league and every player name come out before anything is saved.", SOFT);
    }

    fn done(&self, s: &mut Screen, x: i32, mut y: i32, wide: usize, r: &Report) {
        let end = x + wide as i32;
        s.text(x, y, "\u{221a}", GREEN, true);
        s.text(x + 2, y, "SAVED", WHITE, true);
        let size = format!("{} and {:.1} MB", if r.minutes < 1.5 { "1 minute".into() } else { format!("{:.0} minutes", r.minutes) }, r.megabytes);
        s.text(end - size.len() as i32, y, &size, SOFT, false);
        s.short(x + 2, y + 1, wide - 2, &home(&r.file), CYAN, false);
        y += 3;
        self.caught(s, x, y, wide.min(52), &r.tally);
        y += 4;
        let places: Vec<&str> = r.tally.places.iter().map(|(_, name)| name.as_str()).collect();
        if !places.is_empty() {
            let mut names: Vec<&str> = Vec::new();
            places.iter().for_each(|p| if !names.contains(p) { names.push(p) });
            let at = s.text(x, y, "You went to ", SOFT, false);
            s.short(at, y, wide - 12, &names.join(", "), WHITE, false);
            y += 1;
        }
        let wiped = format!("Wiped {} messages first: login, chat, mail, friends, groups and other players.", grouped(r.wiped()));
        y += paragraph(s, x, y, wide, &wiped, SOFT) + 1;
        keys(s, x, y, wide, &[("S", "Send it"), ("R", "Record again"), ("Q", "Done")]);
        y += 2;
        match &self.note {
            Some(note) => { s.short(x, y, wide, note, GOLD, false); }
            None => { s.short(x, y, wide, "Nothing gets sent by itself. Send opens a GitHub page for the file.", DIM, false); }
        }
        if self.note.is_some() {
            // Short enough to be read off a window 80 letters wide.
            s.text(x, y + 1, "https://github.com/BeLikeBrett/dcuo-rebirth-private-server/issues/new/choose", CYAN, false);
        }
    }
}

/// Words over as many lines as they need. Says how many that were.
fn paragraph(s: &mut Screen, x: i32, y: i32, wide: usize, what: &str, ink: Color) -> i32 {
    let (mut at, mut line) = (x, 0);
    for word in what.split(' ') {
        let long = word.chars().count() as i32;
        if at > x && at + long > x + wide as i32 {
            (at, line) = (x, line + 1);
        }
        at = s.text(at, y + line, word, ink, false) + 1;
    }
    line + 1
}

/// The keys that do something, like on a keyboard.
fn keys(s: &mut Screen, x: i32, y: i32, wide: usize, what: &[(&str, &str)]) {
    let mut at = x;
    for (i, (key, words)) in what.iter().enumerate() {
        if at + 5 + words.len() as i32 > x + wide as i32 {
            break;
        }
        at = s.plate(at, y, &format!(" {key} "), INK, if i == 0 { GOLD } else { SOFT });
        at = s.text(at + 1, y, words, WHITE, i == 0) + 4;
    }
}

/// The next key that means something, if one is pressed in time.
fn key(wait: Duration) -> io::Result<Option<Key>> {
    let end = Instant::now() + wait;
    while event::poll(end.saturating_duration_since(Instant::now()))? {
        let Event::Key(k) = event::read()? else { continue };
        if k.kind != KeyEventKind::Press {
            continue;
        }
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        return Ok(Some(match k.code {
            KeyCode::Char('c' | 'C' | 'd' | 'D') if ctrl => Key::Stop,
            KeyCode::Char('q' | 'Q') | KeyCode::Esc => Key::Stop,
            KeyCode::Char('s' | 'S') => Key::Send,
            KeyCode::Char('r' | 'R') => Key::Again,
            _ => continue,
        }));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_times_read_well() {
        assert_eq!((clock(Duration::from_secs(3 * 3600 + 61)), grouped(1_234_567), grouped(12)), ("3:01:01".into(), "1,234,567".into(), "12".into()));
    }

    /// Nothing is written outside the terminal, however small it is.
    #[test]
    fn fits_every_terminal() {
        let report = Report { file: "/x/recording-1.dcuorec.gz".into(), kept: 9, minutes: 41.0, megabytes: 3.1, dropped: vec![("chat", 12)], tally: Tally::default() };
        let view = View { traffic: vec![5, 900_000, 0], ..View::new() };
        let session = Session::new(Ask::Terminal, || {});
        for (wide, high) in [(0, 0), (1, 1), (10, 4), (40, 12), (80, 24), (200, 60)] {
            let mut s = Screen::new(wide, high);
            view.draw(&mut s, &session);
            view.wiping(&mut s, 1, 1, wide.saturating_sub(4));
            view.recording(&mut s, 1, 1, wide.saturating_sub(4).max(4), &session, 5, Duration::from_secs(5));
            view.done(&mut s, 1, 1, wide.saturating_sub(4).max(4), &report);
        }
    }
}
