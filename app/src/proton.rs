//! The Proton versions on this computer, and which of them starts the game. Linux only.
use recorder::locate::{libraries, steam_roots};
use std::path::{Path, PathBuf};
use std::{env, fs};

#[derive(Clone, PartialEq, Debug)]
pub struct Proton {
    pub name: String,
    pub script: PathBuf,
    /// It can draw straight to a Wayland desktop. Valve's own builds can't yet.
    pub wayland: bool,
}

impl Proton {
    fn at(folder: &Path) -> Option<Self> {
        let script = folder.join("proton");
        let has = |inside: &str| folder.join(inside).join("lib/wine/x86_64-unix/winewayland.so").is_file();
        script.is_file().then(|| Self { name: folder.file_name().unwrap_or_default().to_string_lossy().into_owned(), script, wayland: has("files") || has("dist") })
    }
}

/// Steam's own ones, then the ones the player added.
pub fn installed() -> Vec<Proton> {
    let own = libraries().into_iter().map(|l| l.join("steamapps/common"));
    let added = steam_roots().into_iter().map(|r| r.join("compatibilitytools.d")).chain(["/usr/share/steam/compatibilitytools.d".into()])
        .chain(env::var_os("STEAM_EXTRA_COMPAT_TOOLS_PATHS").iter().flat_map(env::split_paths).collect::<Vec<_>>());
    let mut list: Vec<Proton> = Vec::new();
    for place in own.chain(added) {
        let mut here: Vec<Proton> = fs::read_dir(place).into_iter().flatten().flatten().filter_map(|e| Proton::at(&e.path())).collect();
        here.sort_by(|a, b| natural(&b.name).cmp(&natural(&a.name)));
        // The same folder can be reached in more than one way.
        here.retain(|p| list.iter().all(|l| l.name != p.name));
        list.extend(here);
    }
    list
}

/// Numbers in names count as numbers, so 11-17 comes after 11-2.
fn natural(name: &str) -> Vec<(u64, String)> {
    let mut out = vec![(0u64, String::new())];
    for c in name.to_lowercase().chars() {
        match c.to_digit(10) {
            Some(d) => match out.last_mut().filter(|l| l.1.is_empty()) {
                Some(last) => last.0 = last.0.saturating_mul(10).saturating_add(d.into()),
                None => out.push((d.into(), String::new())),
            },
            None => out.last_mut().expect("it starts with one").1.push(c),
        }
    }
    out
}

/// The one the player chose. Otherwise Valve's newest, which this game is made to run on by Steam too, or for Wayland the newest that has it.
pub fn choose<'a>(list: &'a [Proton], chosen: Option<&str>, wayland: bool) -> Option<&'a Proton> {
    let named = |what: &str| list.iter().find(|p| p.name.contains(what));
    list.iter().find(|p| Some(p.name.as_str()) == chosen)
        .or_else(|| list.iter().filter(|p| wayland && p.wayland).max_by_key(|p| (p.name.contains("Latest"), p.name.contains("GE"), natural(&p.name))))
        .or_else(|| named("Experimental")).or_else(|| list.first())
}

/// What the player wrote in the box for launch options, read the way Steam reads it: `NAME=value wrapper %command% -option`.
#[derive(Default, PartialEq, Debug)]
pub struct Flags {
    pub env: Vec<(String, String)>,
    pub before: Vec<String>,
    pub after: Vec<String>,
}

impl Flags {
    pub fn read(line: &str) -> Self {
        let words = words(line);
        let split = words.iter().position(|w| w == "%command%");
        let mut flags = Self::default();
        for (i, word) in words.into_iter().enumerate() {
            let is_name = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') && !n.as_bytes()[0].is_ascii_digit();
            match (split, word.split_once('=').filter(|(n, _)| is_name(n))) {
                (Some(at), _) if i == at => {}
                (Some(at), _) if i > at => flags.after.push(word),
                (_, Some((name, value))) if flags.before.is_empty() => flags.env.push((name.into(), value.into())),
                (Some(_), _) => flags.before.push(word),
                (None, _) => flags.after.push(word),
            }
        }
        flags
    }
}

/// Splits at spaces, except between quotes.
fn words(line: &str) -> Vec<String> {
    let (mut out, mut word, mut quote, mut any) = (Vec::new(), String::new(), None, false);
    for c in line.chars() {
        match quote {
            Some(q) if q == c => quote = None,
            Some(_) => word.push(c),
            None if c == '"' || c == '\'' => (quote, any) = (Some(c), true),
            None if c.is_whitespace() => {
                if any || !word.is_empty() {
                    out.push(std::mem::take(&mut word));
                }
                any = false;
            }
            None => word.push(c),
        }
    }
    if any || !word.is_empty() {
        out.push(word);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list() -> Vec<Proton> {
        [("Proton - Experimental", false), ("Proton 10.0", false), ("GE-Proton11-2", true), ("GE-Proton11-17", true)]
            .map(|(name, wayland)| Proton { name: name.into(), script: PathBuf::new(), wayland }).into()
    }

    #[test]
    fn chooses_what_makes_sense() {
        let list = list();
        let name = |chosen, wayland| choose(&list, chosen, wayland).unwrap().name.as_str();
        assert_eq!(name(None, false), "Proton - Experimental");
        assert_eq!(name(None, true), "GE-Proton11-17");
        assert_eq!(name(Some("Proton 10.0"), true), "Proton 10.0");
        assert_eq!(name(Some("gone"), false), "Proton - Experimental");
        assert_eq!(choose(&[], None, false), None);
    }

    #[test]
    fn reads_flags_like_steam() {
        let f = Flags::read("PROTON_LOG=1 DXVK_HUD=\"fps, api\" mangohud %command% -nosplash");
        assert_eq!(f.env, [("PROTON_LOG".into(), "1".into()), ("DXVK_HUD".into(), "fps, api".into())]);
        assert_eq!((f.before, f.after), (vec!["mangohud".to_owned()], vec!["-nosplash".to_owned()]));
        let f = Flags::read("DXVK_ASYNC=1 -windowed");
        assert_eq!((f.env.len(), f.after), (1, vec!["-windowed".to_owned()]));
        assert_eq!(Flags::read("  "), Flags::default());
    }
}
