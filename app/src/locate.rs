//! Finds the player's own install of the game, from Steam or Daybreak's launcher. Nothing here changes game files.
use std::fs;
use std::path::{Path, PathBuf};

const FOLDER: &str = "DC Universe Online";

pub fn exe(game: &Path) -> PathBuf {
    game.join("UNREAL3/BINARIES/WIN64/DCGAME.EXE")
}

/// Accepts the game folder itself or any folder a little above or below it.
pub fn from_picked(path: &Path) -> Option<PathBuf> {
    path.ancestors().take(5).map(Path::to_path_buf)
        .chain([path.join(FOLDER), path.join("steamapps/common").join(FOLDER)])
        .find(|p| exe(p).is_file())
}

pub fn find() -> Option<PathBuf> {
    let steam = libraries().into_iter().map(|l| l.join("steamapps/common").join(FOLDER));
    // Daybreak's own launcher, without Steam.
    let own = ["Daybreak Game Company", "Sony Online Entertainment"].into_iter()
        .filter_map(|maker| fs::read_dir(Path::new("C:\\Users\\Public").join(maker).join("Installed Games")).ok())
        .flat_map(|games| games.flatten().map(|g| g.path()));
    steam.chain(own).find(|p| exe(p).is_file())
}

/// Every Steam library folder on this computer.
pub fn libraries() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for root in steam_roots() {
        if let Ok(text) = fs::read_to_string(root.join("steamapps/libraryfolders.vdf")) {
            out.extend(library_paths(&text));
        }
        out.push(root);
    }
    out
}

fn library_paths(vdf: &str) -> Vec<PathBuf> {
    vdf.lines()
        .filter_map(|l| l.trim().strip_prefix("\"path\"")?.trim().strip_prefix('"')?.strip_suffix('"'))
        .map(|p| PathBuf::from(p.replace("\\\\", "\\")))
        .collect()
}

#[cfg(windows)]
pub fn steam_roots() -> Vec<PathBuf> {
    let key = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).open_subkey("Software\\Valve\\Steam");
    let saved = key.and_then(|k| k.get_value::<String, _>("SteamPath")).ok().map(PathBuf::from);
    saved.into_iter().chain(["C:\\Program Files (x86)\\Steam".into()]).collect()
}

#[cfg(not(windows))]
pub fn steam_roots() -> Vec<PathBuf> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else { return Vec::new() };
    [".local/share/Steam", ".steam/steam", ".var/app/com.valvesoftware.Steam/.local/share/Steam"]
        .iter().map(|p| home.join(p)).filter(|p| p.is_dir()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_library_folders() {
        let vdf = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\Games\\\\Steam\"\n\t\t\"label\"\t\t\"\"\n\t}\n}";
        assert_eq!(library_paths(vdf), [PathBuf::from("D:\\Games\\Steam")]);
    }
}
