//! LEDForeverSync desktop app: a tray app that sends the LEDForeverSync addon's
//! saved data to the WoW: Forever plugin on an LEDMatrix display.
//!
//! It reads only `LEDForeverSync.lua` and `TradeSkillMaster.lua` from the WoW
//! folder, talks only to the display it was paired with, and stores nothing
//! but its settings (the display's address and the token pairing gave it).

mod pi;
mod sync;
mod wow;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager, State, WindowEvent, Wry};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_dialog::DialogExt;

use sync::{Settings, Shared, Status};

type AppState = Arc<Shared>;

/// The tray menu line that shows how syncing is going.
struct TrayLine(Mutex<Option<MenuItem<Wry>>>);

/// Everything the settings window shows, sent after every command.
#[derive(Serialize)]
struct View {
    version: String,
    paired: bool,
    pi_host: Option<String>,
    pi_name: Option<String>,
    wow_path: Option<String>,
    has_addon_data: bool,
    autostart: bool,
    status: Status,
}

/// Build the window's [`View`] from the current settings and status.
fn view(app: &AppHandle, shared: &Shared) -> View {
    let s: Settings = shared.settings.lock().unwrap().clone();
    let has_addon_data = s.wow_path.as_deref().map(|p| wow::has_addon_data(&PathBuf::from(p))).unwrap_or(false);
    View {
        version: app.package_info().version.to_string(),
        paired: s.paired(),
        pi_host: s.pi_host.clone(),
        pi_name: s.pi_name.clone(),
        wow_path: s.wow_path.clone(),
        has_addon_data,
        autostart: app.autolaunch().is_enabled().unwrap_or(false),
        status: shared.status.lock().unwrap().clone(),
    }
}

/// Put a one-line summary of `status` on the tray menu.
pub(crate) fn tray_status(app: &AppHandle, status: &Status) {
    let text = match status.state.as_str() {
        "ok" => match status.last_sync {
            Some(_) => format!("Synced: {}", if status.message.is_empty() { "ok" } else { &status.message }),
            None => "Synced".to_string(),
        },
        "error" => "Can't reach the display".to_string(),
        "unpaired" => "Not paired: open to pair again".to_string(),
        "waiting" => "Waiting for WoW data".to_string(),
        _ => "Not set up yet".to_string(),
    };
    let text: String = text.chars().take(60).collect();
    if let Some(item) = app.state::<TrayLine>().0.lock().unwrap().as_ref() {
        let _ = item.set_text(text);
    }
}

/// Show and focus the settings window (it hides to the tray when closed).
fn show_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// Start with the computer. On Linux the login entry also gets a `TryExec` line, so
/// if the app is uninstalled without turning this off, the desktop skips the entry
/// instead of trying to launch a program that's gone.
fn enable_autostart(app: &AppHandle) -> Result<(), String> {
    app.autolaunch().enable().map_err(|e| e.to_string())?;
    #[cfg(target_os = "linux")]
    add_try_exec(app);
    Ok(())
}

#[cfg(target_os = "linux")]
fn add_try_exec(app: &AppHandle) {
    let Some(home) = dirs::home_dir() else { return };
    let file = home.join(".config/autostart").join(format!("{}.desktop", app.package_info().name));
    let Ok(text) = std::fs::read_to_string(&file) else { return };
    if let Some(patched) = with_try_exec(&text) {
        let _ = std::fs::write(&file, patched);
    }
}

/// The login entry with `TryExec=<program>` added before `Exec=`, or None if it has one.
#[cfg(target_os = "linux")]
fn with_try_exec(text: &str) -> Option<String> {
    if text.lines().any(|l| l.starts_with("TryExec=")) {
        return None;
    }
    let exec = text.lines().find_map(|l| l.strip_prefix("Exec="))?;
    let program = exec.strip_suffix(" --minimized").unwrap_or(exec).trim();
    let mut out = String::new();
    for l in text.lines() {
        if l.starts_with("Exec=") {
            out += &format!("TryExec={program}\n");
        }
        out += l;
        out.push('\n');
    }
    Some(out)
}

// ----------------------------------------------------------------------
// commands for the settings window
// ----------------------------------------------------------------------

/// The window's initial state.
#[tauri::command]
fn get_state(app: AppHandle, shared: State<'_, AppState>) -> View {
    view(&app, &shared)
}

/// WoW: Forever installs found on this computer.
#[tauri::command(async)]
fn find_wow() -> Vec<String> {
    wow::find().into_iter().map(|p| p.to_string_lossy().into_owned()).collect()
}

/// Accept a folder the user picked if it is (or contains) a WoW: Forever install, and save it.
fn use_wow_path(app: &AppHandle, shared: &Shared, path: PathBuf) -> Result<View, String> {
    let forever = wow::normalize(&path)
        .ok_or("That folder doesn't look like WoW: Forever. Pick the _forever_ folder inside World of Warcraft.")?;
    shared.settings.lock().unwrap().wow_path = Some(forever.to_string_lossy().into_owned());
    shared.save()?;
    shared.poke();
    Ok(view(app, shared))
}

/// Use a typed or detected WoW folder.
#[tauri::command(async)]
fn set_wow(app: AppHandle, shared: State<'_, AppState>, path: String) -> Result<View, String> {
    use_wow_path(&app, &shared, PathBuf::from(path))
}

/// Ask for the WoW folder with the system's folder picker. None if cancelled.
#[tauri::command(async)]
fn pick_wow(app: AppHandle, shared: State<'_, AppState>) -> Result<Option<View>, String> {
    let Some(picked) = app.dialog().file().set_title("Choose your World of Warcraft folder").blocking_pick_folder()
    else {
        return Ok(None);
    };
    let path = picked.into_path().map_err(|e| e.to_string())?;
    use_wow_path(&app, &shared, path).map(Some)
}

/// Displays on the network (mDNS, about 3 seconds), keeping only ones that answer as WoW: Forever.
#[tauri::command(async)]
fn find_displays() -> Vec<pi::Found> {
    pi::discover(Duration::from_secs(3))
        .into_iter()
        .filter(|f| pi::hello(&f.host).is_ok())
        .collect()
}

/// Check a typed address answers as a WoW: Forever display.
#[tauri::command(async)]
fn check_display(host: String) -> Result<pi::Hello, String> {
    pi::hello(&host).map_err(|e| e.to_string())
}

/// Ask the display to put its pairing code on the panel (for about two minutes).
#[tauri::command(async)]
fn show_code(host: String) -> Result<u64, String> {
    pi::show_code(host.trim()).map_err(|e| e.to_string())
}

/// Pair with the code from the panel, save the token, turn on start-at-login and send straight away.
#[tauri::command(async)]
fn pair(app: AppHandle, shared: State<'_, AppState>, host: String, code: String) -> Result<View, String> {
    let host = host.trim().to_string();
    let hello = pi::hello(&host).map_err(|e| e.to_string())?;
    let device = gethostname::gethostname().to_string_lossy().into_owned();
    let token = pi::pair(&host, code.trim(), &device).map_err(|e| match e {
        pi::PiError::Refused(m) if m == "wrong code" => "That code didn't match. Check the panel and try again.".into(),
        other => other.to_string(),
    })?;
    {
        let mut s = shared.settings.lock().unwrap();
        s.pi_host = Some(host);
        s.pi_name = Some(hello.host);
        s.pi_id = hello.id;
        s.token = Some(token);
    }
    shared.save()?;
    // Starting with the computer is what makes it hands-off; the switch in the window turns it off.
    let _ = enable_autostart(&app);
    // The worker sends straight away (it sees a newly paired display).
    shared.set_status(&app, "waiting", "Sending your characters...".into(), None);
    shared.poke();
    Ok(view(&app, &shared))
}

/// Wakes the background worker rather than sending here, so a click can't race
/// a send the worker already started; the result arrives as a "status" event.
#[tauri::command]
fn sync_now(app: AppHandle, shared: State<'_, AppState>) -> View {
    let state = shared.status.lock().unwrap().state.clone();
    shared.set_status(&app, &state, "Syncing...".into(), None);
    shared.poke();
    view(&app, &shared)
}

/// Disconnect: tell the display to forget this PC (if it's reachable) and clear the pairing.
#[tauri::command(async)]
fn unpair(app: AppHandle, shared: State<'_, AppState>) -> Result<View, String> {
    let (host, token) = {
        let s = shared.settings.lock().unwrap();
        (s.pi_host.clone(), s.token.clone())
    };
    if let (Some(h), Some(t)) = (host, token) {
        let _ = pi::unpair(&h, &t); // best effort: the display may be off
    }
    {
        let mut s = shared.settings.lock().unwrap();
        s.token = None;
        s.pi_host = None;
        s.pi_name = None;
        s.pi_id = None;
    }
    shared.save()?;
    shared.set_status(&app, "setup", "Not paired with a display yet".into(), None);
    Ok(view(&app, &shared))
}

/// The "Start when I log in" switch.
#[tauri::command]
fn set_autostart(app: AppHandle, shared: State<'_, AppState>, on: bool) -> Result<View, String> {
    let launcher = app.autolaunch();
    if on { enable_autostart(&app) } else { launcher.disable().map_err(|e| e.to_string()) }?;
    Ok(view(&app, &shared))
}

// ----------------------------------------------------------------------
// startup
// ----------------------------------------------------------------------

/// The tray icon and its menu: a status line, Sync now, Open, Quit.
fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let status = MenuItem::with_id(app, "status", "Starting...", false, None::<&str>)?;
    let sync_now = MenuItem::with_id(app, "sync", "Sync now", true, None::<&str>)?;
    let open = MenuItem::with_id(app, "open", "Open LEDForeverSync", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&status, &sep, &sync_now, &open, &quit])?;
    *app.state::<TrayLine>().0.lock().unwrap() = Some(status);
    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("LEDForeverSync")
        .menu(&menu)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "sync" => app.state::<AppState>().poke(),
            "open" => show_window(app),
            "quit" => app.exit(0),
            _ => {}
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

/// Start the app: one instance only, tray, settings, background worker, and the window
/// unless it was started at login (`--minimized`) and is already set up.
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_window(app)))
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, Some(vec!["--minimized"])))
        .plugin(tauri_plugin_dialog::init())
        .manage(TrayLine(Mutex::new(None)))
        .setup(|app| {
            let dir = app.path().app_config_dir()?;
            let shared = Shared::load(dir.join("settings.json"));
            {
                // First run: look for the WoW folder straight away.
                let mut s = shared.settings.lock().unwrap();
                if s.wow_path.is_none() {
                    s.wow_path = wow::find().first().map(|p| p.to_string_lossy().into_owned());
                }
            }
            let _ = shared.save();
            let ready = shared.settings.lock().unwrap().paired();
            app.manage(shared.clone());
            build_tray(app.handle())?;
            // Older installs wrote the login entry without TryExec.
            #[cfg(target_os = "linux")]
            if app.autolaunch().is_enabled().unwrap_or(false) {
                add_try_exec(app.handle());
            }
            let handle = app.handle().clone();
            std::thread::Builder::new().name("sync".into()).spawn(move || sync::worker(handle, shared))?;
            let minimized = std::env::args().any(|a| a == "--minimized");
            if !(ready && minimized) {
                show_window(app.handle());
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the window keeps the app running in the tray.
            if let WindowEvent::CloseRequested { api, .. } = event {
                let _ = window.hide();
                api.prevent_close();
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            find_wow,
            set_wow,
            pick_wow,
            find_displays,
            check_display,
            show_code,
            pair,
            sync_now,
            unpair,
            set_autostart
        ])
        .run(tauri::generate_context!())
        .expect("LEDForeverSync failed to start");
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    #[test]
    fn login_entry_gets_try_exec_once() {
        let entry = "[Desktop Entry]\nName=LEDForeverSync\nExec=/usr/bin/ledforeversync --minimized\nTerminal=false";
        let patched = super::with_try_exec(entry).unwrap();
        assert!(patched.contains("TryExec=/usr/bin/ledforeversync\nExec=/usr/bin/ledforeversync --minimized\n"));
        assert!(super::with_try_exec(&patched).is_none());
    }
}
