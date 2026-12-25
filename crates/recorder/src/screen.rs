//! A terminal as a grid of characters with colors. Only what changed since the last picture is written.
use std::io::{self, Write};

pub type Color = [u8; 3];

/// The app's colors.
pub const WHITE: Color = [240, 232, 214];
pub const SOFT: Color = [150, 166, 186];
pub const DIM: Color = [88, 104, 126];
pub const CYAN: Color = [138, 196, 226];
pub const BLUE: Color = [40, 98, 176];
pub const GREEN: Color = [142, 192, 74];
pub const GOLD: Color = [232, 170, 48];
pub const RED: Color = [214, 70, 54];
pub const INK: Color = [16, 22, 32];

pub fn mix(a: Color, b: Color, t: f32) -> Color {
    std::array::from_fn(|i| (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * t.clamp(0.0, 1.0)) as u8)
}

#[derive(Clone, Copy, PartialEq)]
struct Cell {
    sign: char,
    ink: Color,
    paper: Option<Color>,
    bold: bool,
}

const EMPTY: Cell = Cell { sign: ' ', ink: WHITE, paper: None, bold: false };

/// Two dots of a picture fit in one place: one above the other.
const UPPER: char = '\u{2580}';
const LOWER: char = '\u{2584}';

pub struct Screen {
    pub wide: usize,
    pub high: usize,
    cells: Vec<Cell>,
    shown: Vec<Cell>,
    /// Terminals that don't know 16 million colors get the nearest of 256.
    rich: bool,
}

/// Whether the terminal shows any color, rather than one of 256.
pub fn is_rich() -> bool {
    let has = |name: &str, words: &[&str]| std::env::var(name).is_ok_and(|v| words.iter().any(|w| v.to_ascii_lowercase().contains(w)));
    cfg!(windows) || std::env::var_os("WT_SESSION").is_some() || has("COLORTERM", &["truecolor", "24bit"]) || has("TERM", &["kitty", "direct", "ghostty", "alacritty", "foot"])
}

fn paint(out: &mut Vec<u8>, what: u8, c: Color, rich: bool) {
    if rich {
        let _ = write!(out, "\x1b[{what};2;{};{};{}m", c[0], c[1], c[2]);
    } else {
        let level = |v: u8| if v < 48 { 0 } else if v < 115 { 1 } else { (u16::from(v) - 35) / 40 };
        let _ = write!(out, "\x1b[{what};5;{}m", 16 + 36 * level(c[0]) + 6 * level(c[1]) + level(c[2]));
    }
}

impl Screen {
    pub fn new(wide: usize, high: usize) -> Self {
        Self { wide, high, cells: vec![EMPTY; wide * high], shown: Vec::new(), rich: is_rich() }
    }

    pub fn clear(&mut self) {
        self.cells.fill(EMPTY);
    }

    fn cell(&mut self, x: i32, y: i32) -> Option<&mut Cell> {
        let (x, y) = (usize::try_from(x).ok()?, usize::try_from(y).ok()?);
        (x < self.wide && y < self.high).then(|| &mut self.cells[y * self.wide + x])
    }

    /// Writes a word and says where it ends.
    pub fn text(&mut self, x: i32, y: i32, what: &str, ink: Color, bold: bool) -> i32 {
        self.write(x, y, what, ink, None, bold)
    }

    /// Text cut off to fit a width.
    pub fn short(&mut self, x: i32, y: i32, wide: usize, what: &str, ink: Color, bold: bool) -> i32 {
        let cut: String = if what.chars().count() > wide { what.chars().take(wide.saturating_sub(3)).chain("...".chars()).collect() } else { what.into() };
        self.text(x, y, &cut, ink, bold)
    }

    fn write(&mut self, x: i32, y: i32, what: &str, ink: Color, paper: Option<Color>, bold: bool) -> i32 {
        let mut at = x;
        for sign in what.chars() {
            if let Some(c) = self.cell(at, y) {
                *c = Cell { sign, ink, paper: paper.or(c.paper), bold };
            }
            at += 1;
        }
        at
    }

    /// Words on a plate of one color.
    pub fn plate(&mut self, x: i32, y: i32, what: &str, ink: Color, paper: Color) -> i32 {
        self.write(x, y, what, ink, Some(paper), true)
    }

    /// One dot of a picture. Dots are square: `y` counts half lines.
    pub fn dot(&mut self, x: i32, y: i32, color: Color) {
        let Some(c) = self.cell(x, y.div_euclid(2)) else { return };
        let up = y.rem_euclid(2) == 0;
        // Both halves of the place have their own color: the sign's and the paper's.
        *c = match (c.sign, up) {
            (UPPER, false) => Cell { paper: Some(color), ..*c },
            (LOWER, true) => Cell { sign: UPPER, ink: color, paper: Some(c.ink), bold: false },
            (_, true) => Cell { sign: UPPER, ink: color, paper: None, bold: false },
            (_, false) => Cell { sign: LOWER, ink: color, paper: None, bold: false },
        };
    }

    /// Everything as text with colors, line by line, for a terminal that keeps scrolling.
    pub fn lines(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for row in self.cells.chunks(self.wide) {
            let end = row.iter().rposition(|c| *c != EMPTY).map_or(0, |n| n + 1);
            let mut last = EMPTY;
            for c in &row[..end] {
                self.put(&mut out, &mut last, c);
            }
            out.extend(b"\x1b[0m\r\n");
        }
        out
    }

    fn put(&self, out: &mut Vec<u8>, last: &mut Cell, c: &Cell) {
        if (c.bold, c.paper) != (last.bold, last.paper) {
            out.extend(b"\x1b[0m");
            if c.bold {
                out.extend(b"\x1b[1m");
            }
            if let Some(paper) = c.paper {
                paint(out, 48, paper, self.rich);
            }
            paint(out, 38, c.ink, self.rich);
        } else if c.ink != last.ink || *last == EMPTY {
            paint(out, 38, c.ink, self.rich);
        }
        out.extend(c.sign.encode_utf8(&mut [0; 4]).bytes());
        *last = *c;
    }

    /// Shows the picture, all of it at once.
    pub fn show(&mut self, to: &mut impl Write) -> io::Result<()> {
        let mut out = b"\x1b[?2026h".to_vec();
        let new = self.shown.len() != self.cells.len();
        if new {
            out.extend(b"\x1b[0m\x1b[2J");
        }
        for y in 0..self.high {
            let (mut last, mut next) = (EMPTY, None);
            for x in 0..self.wide {
                let at = y * self.wide + x;
                if if new { self.cells[at] == EMPTY } else { self.cells[at] == self.shown[at] } {
                    continue;
                }
                if next != Some(x) {
                    let _ = write!(out, "\x1b[0m\x1b[{};{}H", y + 1, x + 1);
                    last = EMPTY;
                }
                self.put(&mut out, &mut last, &self.cells[at]);
                next = Some(x + 1);
            }
        }
        out.extend(b"\x1b[0m\x1b[?2026l");
        self.shown.clone_from(&self.cells);
        to.write_all(&out)?;
        to.flush()
    }
}

/// The letters of the logo, seven dots wide and eight high.
const LETTERS: [(char, [&str; 8]); 9] = [
    ('D', ["######.", "#######", "##...##", "##...##", "##...##", "##...##", "#######", "######."]),
    ('C', [".######", "#######", "##.....", "##.....", "##.....", "##.....", "#######", ".######"]),
    ('U', ["##...##", "##...##", "##...##", "##...##", "##...##", "##...##", "#######", ".#####."]),
    ('N', ["##...##", "###..##", "####.##", "#######", "##.####", "##..###", "##...##", "##...##"]),
    ('I', ["##", "##", "##", "##", "##", "##", "##", "##"]),
    ('V', ["##...##", "##...##", "##...##", "##...##", ".##.##.", ".##.##.", "..###..", "...#..."]),
    ('E', ["######", "######", "##....", "#####.", "#####.", "##....", "######", "######"]),
    ('R', ["######.", "#######", "##...##", "#######", "######.", "##.##..", "##..##.", "##...##"]),
    ('S', [".######", "#######", "##.....", "######.", ".######", ".....##", "#######", "######."]),
];
/// How many places the logo takes.
pub const LOGO: (usize, usize) = (74, 5);

/// The logo of the launcher, printed on cheap paper: the ink is missing here and there.
pub fn logo(s: &mut Screen, x: i32, y: i32) {
    let mut at = x;
    for letter in "DC UNIVERSE".chars() {
        let Some((_, rows)) = LETTERS.iter().find(|(l, _)| *l == letter) else {
            at += 2;
            continue;
        };
        for (n, row) in rows.iter().enumerate() {
            for (i, _) in row.bytes().enumerate().filter(|(_, b)| *b == b'#') {
                let (px, py) = (at + i as i32, 2 * y + n as i32);
                let worn = (px * 7919 + py * 104_729 + (px * py) * 31).rem_euclid(97);
                let shade = 0.02 + 0.045 * n as f32 + match worn { 0..=2 => 0.42, 3..=9 => 0.18, _ => 0.0 };
                s.dot(px, py, mix(WHITE, INK, shade));
            }
        }
        at += rows[0].len() as i32 + 1;
    }
    let wide = LOGO.0 as i32;
    for i in 0..wide {
        let worn = (i * 7919).rem_euclid(31) < 3;
        s.plate(x + i, y + 4, " ", WHITE, mix(BLUE, INK, if worn { 0.22 } else { 0.0 }));
    }
    let name = "REBIRTH";
    let step = (wide - 14) / (name.len() as i32 - 1);
    for (i, letter) in name.chars().enumerate() {
        s.text(x + (wide - step * (name.len() as i32 - 1)) / 2 + step * i as i32, y + 4, &letter.to_string(), WHITE, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_are_as_wide_as_they_say() {
        let wide: usize = "DC UNIVERSE".chars().map(|l| LETTERS.iter().find(|(n, _)| *n == l).map_or(2, |(_, rows)| rows[0].len() + 1)).sum();
        assert_eq!(wide - 1, LOGO.0);
        assert!(LETTERS.iter().all(|(_, rows)| rows.iter().all(|r| r.len() == rows[0].len())));
    }

    #[test]
    fn only_changes_are_written() {
        let mut s = Screen::new(20, 3);
        let shown = |s: &mut Screen| { let mut out = Vec::new(); s.show(&mut out).unwrap(); String::from_utf8(out).unwrap() };
        s.text(2, 1, "one two", WHITE, false);
        assert!(shown(&mut s).contains("\x1b[2;3H"));
        s.text(6, 1, "ten", WHITE, false);
        let out = shown(&mut s);
        assert!(out.contains("\x1b[2;7H") || out.contains("\x1b[2;8H"));
        assert!(!out.contains("one") && !out.contains("\x1b[2J"));
        s.text(18, 9, "outside", WHITE, false);
        s.text(18, 0, "outside", WHITE, false);
        assert!(shown(&mut s).contains("ou"));
    }

    #[test]
    fn two_dots_share_a_place() {
        let mut s = Screen::new(3, 2);
        s.dot(1, 2, RED);
        s.dot(1, 3, GREEN);
        assert!(s.cells[4] == Cell { sign: UPPER, ink: RED, paper: Some(GREEN), bold: false });
        s.dot(2, 3, RED);
        s.dot(2, 2, GREEN);
        assert!(s.cells[5] == Cell { sign: UPPER, ink: GREEN, paper: Some(RED), bold: false });
    }
}
