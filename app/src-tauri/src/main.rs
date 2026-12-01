// No console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

/// Entry point: everything lives in the library so it can be tested.
fn main() {
    ledforeversync_lib::run()
}
