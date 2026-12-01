//! Settings, status, and the background worker that watches the files.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

use crate::{pi, wow};

/// Check the files this often (metadata only: costs nothing).
const POLL: Duration = Duration::from_secs(3);
/// WoW writes SavedVariables in one go on logout; wait so a file isn't read half-written.
const SETTLE: Duration = Duration::from_secs(2);
/// After a failed send, try again this often.
const RETRY: Duration = Duration::from_secs(30);
/// Resend now and then even without changes, so a restarted Pi has the data.
const HEARTBEAT: Duration = Duration::from_secs(30 * 60);
/// When the display stops answering, look for it on the network at most this often
/// (its address may have changed); each look takes a few seconds.
const RELOCATE_EVERY: Duration = Duration::from_secs(2 * 60);

static LAST_LOOK: Mutex<Option<Instant>> = Mutex::new(None);

/// What the app remembers between runs (`settings.json` in the app's config folder).
#[derive(Serialize, Deserialize, Default, Clone)]
pub struct Settings {
    /// The display's address as `host:port`.
    pub pi_host: Option<String>,
    /// The display's hostname, used to find it again if its address changes.
    pub pi_name: Option<String>,
    /// The display's random install id (see `pi::Hello::id`); None for displays paired
    /// with an older plugin, which are then matched by name only.
    #[serde(default)]
    pub pi_id: Option<String>,
    /// The device token from pairing. Treated like a password: the file is owner-only.
    pub token: Option<String>,
    /// The `_forever_` folder.
    pub wow_path: Option<String>,
}

impl Settings {
    /// Paired with a display (an address and a token).
    pub fn paired(&self) -> bool {
        self.pi_host.is_some() && self.token.is_some()
    }
}

/// How syncing is going, shown in the window and the tray.
#[derive(Serialize, Clone, Default)]
pub struct Status {
    /// "setup", "waiting", "ok", "error" or "unpaired".
    pub state: String,
    /// Details for the window, e.g. the error or the characters sent.
    pub message: String,
    /// When the last successful send happened (Unix seconds).
    pub last_sync: Option<u64>,
    /// The characters the display read from the last send.
    pub characters: Vec<String>,
}

/// State shared by the window's commands and the background worker.
pub struct Shared {
    pub settings: Mutex<Settings>,
    pub status: Mutex<Status>,
    /// Where `settings` is saved.
    path: PathBuf,
    /// Set and signalled by [`Shared::poke`] to wake the worker early.
    wake: (Mutex<bool>, Condvar),
}

/// The current time in Unix seconds.
pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Shared {
    /// Load the settings from `path` (defaults if missing or unreadable).
    pub fn load(path: PathBuf) -> Arc<Shared> {
        let settings: Settings =
            fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        let status = Status { state: "setup".into(), ..Default::default() };
        Arc::new(Shared { settings: Mutex::new(settings), status: Mutex::new(status), path, wake: Default::default() })
    }

    /// Settings hold the device token: written owner-only.
    pub fn save(&self) -> Result<(), String> {
        let data = serde_json::to_string_pretty(&*self.settings.lock().unwrap()).map_err(|e| e.to_string())?;
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let tmp = self.path.with_extension("tmp");
        write_private(&tmp, data.as_bytes()).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &self.path).map_err(|e| e.to_string())
    }

    /// Run a sync now instead of waiting for the next change.
    pub fn poke(&self) {
        let (lock, cvar) = &self.wake;
        *lock.lock().unwrap() = true;
        cvar.notify_all();
    }

    /// Sleep up to `d`, or until poked. True if poked.
    fn wait(&self, d: Duration) -> bool {
        let (lock, cvar) = &self.wake;
        let guard = lock.lock().unwrap();
        let (mut guard, _) = cvar.wait_timeout_while(guard, d, |poked| !*poked).unwrap();
        std::mem::replace(&mut *guard, false)
    }

    /// Update the status, tell the window (a "status" event) and update the tray line.
    /// `synced` is the character list after a successful send.
    pub fn set_status(&self, app: &AppHandle, state: &str, message: String, synced: Option<Vec<String>>) {
        let snapshot = {
            let mut st = self.status.lock().unwrap();
            st.state = state.into();
            st.message = message;
            if let Some(chars) = synced {
                st.last_sync = Some(now_secs());
                st.characters = chars;
            }
            st.clone()
        };
        let _ = app.emit("status", snapshot.clone());
        crate::tray_status(app, &snapshot);
    }
}

/// Write a file only its owner can read (it holds the device token).
#[cfg(unix)]
fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?;
    f.write_all(data)
}

/// Write a file under the user's profile (already private to them on Windows).
#[cfg(not(unix))]
fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    fs::write(path, data) // %APPDATA% is already per-user
}

/// The display went quiet: if its address changed (the router gave the Pi a new
/// one), find it again by the name it reported when pairing. If its install id
/// is known, a candidate must also report that same id, so another display with
/// the same hostname (LEDMatrix's default is `ledpi`) is never picked by mistake.
/// Returns the new address.
fn relocate(host: &str, name: Option<&str>, id: Option<&str>) -> Option<String> {
    let name = name?;
    {
        let mut last = LAST_LOOK.lock().unwrap();
        if last.map(|t| t.elapsed() < RELOCATE_EVERY).unwrap_or(false) {
            return None;
        }
        *last = Some(Instant::now());
    }
    pi::discover(Duration::from_secs(3))
        .into_iter()
        .filter(|f| f.name.eq_ignore_ascii_case(name) && f.host != host)
        .find(|f| {
            pi::hello(&f.host)
                .map(|h| h.host.eq_ignore_ascii_case(name) && (id.is_none() || h.id.as_deref() == id))
                .unwrap_or(false)
        })
        .map(|f| f.host)
}

/// Send the files once. Only the worker calls this, so two sends never overlap.
fn send(app: &AppHandle, shared: &Shared) -> bool {
    let settings = shared.settings.lock().unwrap().clone();
    let (Some(host), Some(token)) = (settings.pi_host.clone(), settings.token.clone()) else {
        shared.set_status(app, "setup", "Not paired with a display yet".into(), None);
        return false;
    };
    let Some(path) = settings.wow_path.clone() else {
        shared.set_status(app, "setup", "Choose your WoW: Forever folder".into(), None);
        return false;
    };
    let files = wow::read(Path::new(&path));
    if files.is_empty() {
        shared.set_status(
            app,
            "waiting",
            "Waiting for the addon's data: log in to a character, then log out or /reload".into(),
            None,
        );
        return true; // nothing to send is not a failure
    }
    let mut result = pi::sync(&host, &token, &files);
    if matches!(result, Err(pi::PiError::Offline(_))) {
        if let Some(moved) = relocate(&host, settings.pi_name.as_deref(), settings.pi_id.as_deref()) {
            result = pi::sync(&moved, &token, &files);
            if result.is_ok() {
                shared.settings.lock().unwrap().pi_host = Some(moved);
                let _ = shared.save();
            }
        }
    }
    match result {
        Ok(chars) => {
            let msg = if chars.is_empty() { "Sent (no characters yet)".to_string() } else { chars.join(", ") };
            shared.set_status(app, "ok", msg, Some(chars));
            true
        }
        Err(pi::PiError::Unpaired) => {
            {
                let mut s = shared.settings.lock().unwrap();
                s.token = None;
            }
            let _ = shared.save();
            shared.set_status(app, "unpaired", pi::PiError::Unpaired.to_string(), None);
            false
        }
        Err(e) => {
            shared.set_status(app, "error", e.to_string(), None);
            false
        }
    }
}

/// The background loop: send whenever WoW rewrites the files.
pub fn worker(app: AppHandle, shared: Arc<Shared>) {
    let mut last_print: Option<Vec<(PathBuf, u64, f64)>> = None;
    let mut last_sent = Instant::now() - HEARTBEAT;
    let mut failed_at: Option<Instant> = None;
    let mut first = true;
    loop {
        let poked = if first { true } else { shared.wait(POLL) };
        first = false;
        let settings = shared.settings.lock().unwrap().clone();
        if !settings.paired() || settings.wow_path.is_none() {
            last_print = None;
            continue;
        }
        let print = wow::fingerprint(Path::new(settings.wow_path.as_deref().unwrap_or_default()));
        let changed = last_print.as_ref() != Some(&print);
        let retry = failed_at.map(|t| t.elapsed() >= RETRY).unwrap_or(false);
        if !(poked || changed || retry || last_sent.elapsed() >= HEARTBEAT) {
            continue;
        }
        if changed && last_print.is_some() {
            std::thread::sleep(SETTLE);
        }
        if send(&app, &shared) {
            last_sent = Instant::now();
            failed_at = None;
            last_print = Some(wow::fingerprint(Path::new(settings.wow_path.as_deref().unwrap_or_default())));
        } else {
            failed_at = Some(Instant::now());
            last_print = Some(print);
        }
    }
}

#[cfg(test)]
mod tests {
    /// Needs a WoW: Forever display on the network: `LFS_PI_NAME=ledpi cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn relocate_finds_a_display_that_moved() {
        let name = std::env::var("LFS_PI_NAME").unwrap_or_else(|_| "ledpi".into());
        let found = super::relocate("192.0.2.1:5771", Some(&name), None).expect("display not found");
        assert!(crate::pi::hello(&found).is_ok());
        assert!(super::relocate("192.0.2.1:5771", Some(&name), None).is_none(), "second look within 2 min is skipped");
    }
}
