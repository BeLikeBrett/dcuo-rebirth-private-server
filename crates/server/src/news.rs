//! What happens on the server, in plain words for the player. The launcher shows the lines that start with NEWS.
use crate::conn::Conn;
use crate::store::Store;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// Whether news goes out with the time of day in front, as whoever shows it to the player wants it.
static TIMED: AtomicBool = AtomicBool::new(false);

pub fn timed() {
    TIMED.store(true, Relaxed);
}

/// The hour and minute on this computer's clock.
#[cfg(unix)]
fn clock() -> (i32, i32) {
    /// C's `struct tm`: nine numbers, then the time zone's.
    #[repr(C)]
    struct Tm {
        numbers: [i32; 9],
        offset: i64,
        zone: *const u8,
    }
    extern "C" {
        fn time(to: *mut i64) -> i64;
        fn localtime_r(seconds: *const i64, to: *mut Tm) -> *mut Tm;
    }
    let mut tm = Tm { numbers: [0; 9], offset: 0, zone: std::ptr::null() };
    // SAFETY: both functions only write into the values handed to them, which live until they return.
    unsafe {
        let seconds = time(std::ptr::null_mut());
        localtime_r(&seconds, &mut tm);
    }
    (tm.numbers[2], tm.numbers[1])
}

#[cfg(windows)]
fn clock() -> (i32, i32) {
    extern "system" {
        fn GetLocalTime(to: *mut [u16; 8]);
    }
    let mut time = [0u16; 8];
    // SAFETY: it only writes the eight numbers of a SYSTEMTIME.
    unsafe { GetLocalTime(&mut time) };
    (i32::from(time[4]), i32::from(time[5]))
}

pub fn say(text: &str) {
    let line: Vec<&str> = text.split_whitespace().collect();
    let time = if TIMED.load(Relaxed) { format!("{:02}:{:02} ", clock().0, clock().1) } else { String::new() };
    // A closed window is no reason to stop the server.
    let _ = writeln!(std::io::stdout(), "NEWS {time}{}", line.join(" "));
    let _ = std::io::stdout().flush();
}

/// A step of a mission: the first, the last, and nothing in between.
pub fn step(mission: &str, task: &str, progress: u32, goal: u32) {
    if goal > 1 && (progress == 1 || progress == goal) {
        say(&format!("{mission}: {task} ({progress}/{goal})."));
    } else if goal <= 1 {
        say(&format!("{mission}: {task}, done."));
    }
}

/// What was last said about a connection's hero.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    who: String,
    level: u32,
    up: bool,
    map: Option<Vec<u8>>,
}

/// Follows one connection's hero: in, out, places, level, knocked out.
pub struct Hero {
    /// (map in capitals, what players call it)
    places: Vec<(String, String)>,
    next: f64,
}

impl Hero {
    pub fn new(places: Vec<(String, String)>) -> Self {
        Self { places: places.into_iter().map(|(title, map)| (map.to_uppercase(), title)).collect(), next: 0. }
    }

    /// `now`: seconds that only go forward.
    pub fn look(&mut self, store: &Store, conn: &mut Conn, now: f64) {
        let Some(location) = conn.location.as_ref().filter(|_| now >= self.next && conn.hero_sent) else { return };
        self.next = now + 0.5;
        let hero = store.character(2);
        let (who, level, up) = (String::from_utf8_lossy(&hero.name).into_owned(), hero.level.0, store.vitals().current > 0);
        let mut old = conn.news.replace(Seen { who: who.clone(), level, up, map: Some(location.map.clone()) });
        if old.as_ref().is_none_or(|old| old.who != who) {
            if let Some(old) = &old {
                say(&format!("{} logged off.", old.who));
            }
            say(&format!("{who} logged in."));
            old = Some(Seen { who: who.clone(), level, up: true, map: None });
        }
        let Some(old) = old else { return };
        if old.map.as_ref() != Some(&location.map) {
            let map: String = location.map.iter().map(|b| *b as char).collect::<String>().to_uppercase();
            match self.places.iter().find(|place| place.0 == map) {
                Some(place) => say(&format!("{who} entered {}.", place.1)),
                None => say(&format!("{who} entered a new area.")),
            }
        }
        if level > old.level {
            say(&format!("{who} is now level {level}."));
        }
        if up != old.up {
            say(&if up { format!("{who} is back up.") } else { format!("{who} was knocked out.") });
        }
    }

    pub fn left(&self, conn: &Conn) {
        if let Some(seen) = &conn.news {
            say(&format!("{} logged off.", seen.who));
        }
    }
}
