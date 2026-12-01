//! Finding the WoW: Forever folder and the SavedVariables the plugin reads.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

pub const ADDON_FILE: &str = "LEDForeverSync.lua";
pub const TSM_FILE: &str = "TradeSkillMaster.lua";
/// The plugin refuses bigger files; no point reading or sending them.
const MAX_FILE: u64 = 6 * 1024 * 1024;

/// One file to send: its name, text and modification time (Unix seconds).
pub struct SavedFile {
    pub name: &'static str,
    pub text: String,
    pub mtime: f64,
}

/// The user's home folder.
fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

/// Expand a path whose components may be a lone `*` (any directory).
fn expand(pattern: &Path) -> Vec<PathBuf> {
    let mut paths = vec![PathBuf::new()];
    for comp in pattern.components() {
        let part = comp.as_os_str();
        if part == "*" {
            let mut next = Vec::new();
            for p in &paths {
                if let Ok(entries) = fs::read_dir(p) {
                    for e in entries.flatten() {
                        if e.path().is_dir() {
                            next.push(e.path());
                        }
                    }
                }
            }
            paths = next;
        } else {
            for p in paths.iter_mut() {
                p.push(part);
            }
        }
    }
    paths
}

/// Every place a WoW: Forever install usually lives on this computer.
fn guesses() -> Vec<PathBuf> {
    let wow = Path::new("World of Warcraft").join("_forever_");
    let mut out: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        for drive in b'C'..=b'Z' {
            let root = PathBuf::from(format!("{}:\\", drive as char));
            for base in ["Program Files (x86)", "Program Files", "", "Games", "Blizzard"] {
                out.push(root.join(base).join(&wow));
            }
        }
    } else if cfg!(target_os = "macos") {
        out.push(PathBuf::from("/Applications").join(&wow));
        out.push(home().join("Applications").join(&wow));
    } else {
        let h = home();
        let pf = Path::new("drive_c").join("Program Files (x86)").join(&wow);
        out.push(h.join("Games").join(&wow));
        out.push(h.join("Games").join("*").join(&pf)); // Lutris
        out.push(h.join(".wine").join(&pf));
        for steam in [".steam/steam", ".local/share/Steam", ".var/app/com.valvesoftware.Steam/data/Steam"] {
            out.push(h.join(steam).join("steamapps/compatdata/*/pfx").join(&pf));
        }
        out.push(h.join(".var/app/com.usebottles.bottles/data/bottles/bottles/*").join(&pf));
        out.push(h.join(".local/share/bottles/bottles/*").join(&pf));
    }
    out
}

/// The `_forever_` folder for a folder the user picked: the install itself,
/// `World of Warcraft`, `WTF`, or anything inside `WTF`.
pub fn normalize(picked: &Path) -> Option<PathBuf> {
    let mut candidates = vec![picked.to_path_buf(), picked.join("_forever_")];
    let mut p = picked;
    while let Some(parent) = p.parent() {
        if p.file_name().map(|n| n == "WTF").unwrap_or(false) {
            candidates.push(parent.to_path_buf());
        }
        p = parent;
    }
    candidates.into_iter().find(|c| c.join("WTF").join("Account").is_dir())
}

/// Installs found on this computer; ones with the addon's data first.
pub fn find() -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    for guess in guesses() {
        for p in expand(&guess) {
            if let Some(n) = normalize(&p) {
                if !found.contains(&n) {
                    found.push(n);
                }
            }
        }
    }
    found.sort_by_key(|p| !has_addon_data(p));
    found
}

/// The two files we read, in every account folder: `WTF/Account/<account>/SavedVariables/<file>`.
/// Nothing else in the WoW folder is ever opened.
fn saved_paths(forever: &Path) -> Vec<(PathBuf, &'static str)> {
    let mut out = Vec::new();
    if let Ok(accounts) = fs::read_dir(forever.join("WTF").join("Account")) {
        let mut accounts: Vec<PathBuf> = accounts.flatten().map(|e| e.path()).collect();
        accounts.sort();
        for acct in accounts {
            let sv = acct.join("SavedVariables");
            for name in [TSM_FILE, ADDON_FILE] {
                let p = sv.join(name);
                if p.is_file() {
                    out.push((p, name));
                }
            }
        }
    }
    out
}

/// The addon has saved data at least once (someone logged out or typed /reload with it installed).
pub fn has_addon_data(forever: &Path) -> bool {
    saved_paths(forever).iter().any(|(_, n)| *n == ADDON_FILE)
}

/// A file's modification time in Unix seconds (0 if unknown).
fn mtime(p: &Path) -> f64 {
    fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Changes whenever WoW rewrites one of the files (cheap: metadata only).
pub fn fingerprint(forever: &Path) -> Vec<(PathBuf, u64, f64)> {
    saved_paths(forever)
        .into_iter()
        .map(|(p, _)| {
            let len = fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            let t = mtime(&p);
            (p, len, t)
        })
        .collect()
}

/// Read the files to send. Files over [`MAX_FILE`] are skipped (the display would refuse them).
pub fn read(forever: &Path) -> Vec<SavedFile> {
    let mut out = Vec::new();
    for (p, name) in saved_paths(forever) {
        if fs::metadata(&p).map(|m| m.len() > MAX_FILE).unwrap_or(true) {
            continue;
        }
        if let Ok(bytes) = fs::read(&p) {
            out.push(SavedFile { name, text: String::from_utf8_lossy(&bytes).into_owned(), mtime: mtime(&p) });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_accepts_any_level_of_the_install() {
        let dir = std::env::temp_dir().join(format!("lfs-test-{}", std::process::id()));
        let forever = dir.join("World of Warcraft").join("_forever_");
        let sv = forever.join("WTF/Account/ME/SavedVariables");
        fs::create_dir_all(&sv).unwrap();
        fs::write(sv.join(ADDON_FILE), "LEDForeverSyncDB = {}").unwrap();
        assert_eq!(normalize(&forever).unwrap(), forever);
        assert_eq!(normalize(&dir.join("World of Warcraft")).unwrap(), forever);
        assert_eq!(normalize(&sv).unwrap(), forever);
        assert!(normalize(&dir).is_none());
        assert!(has_addon_data(&forever));
        assert_eq!(read(&forever).len(), 1);
        assert_eq!(expand(&dir.join("*").join("_forever_")), vec![forever.clone()]);
        fs::remove_dir_all(&dir).unwrap();
    }
}
