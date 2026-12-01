# LEDForeverSync app

A small tray app for the gaming PC. It sends what the LEDForeverSync addon
saves to the **WoW: Forever** plugin on your LEDMatrix display, a few seconds
after each logout or `/reload`. There's nothing to configure beyond a
six-digit code.

## Set up

1. On the display's web page, open the **WoW: Forever** plugin settings and
   set **Companion addon → Transport** to **LEDForeverSync app**. The panel
   shows a pairing code.
2. Install the app from the
   [Releases page](https://github.com/ChuckBuilds/LEDForeverSync/releases)
   (Windows `.msi`, macOS `.dmg`, Linux `.deb` / `.rpm` / `.AppImage`).
3. Open it. It finds your WoW: Forever folder and the display by itself.
   Type the code from the panel and click **Connect**.

That's it. It starts with your computer and lives in the tray; closing the
window keeps it running. **Quit** in the tray menu stops it.

### First launch warnings

The builds aren't code-signed yet, so the first launch asks for a click:

- **Windows**: the browser may say the download "isn't commonly downloaded"
  (choose **Keep**), then SmartScreen shows "Windows protected your PC"
  (choose **More info → Run anyway**). Only the first time.
- **macOS**: open it once, then go to **System Settings → Privacy & Security**
  and click **Open Anyway**.
- **Linux**: the `.deb` and `.rpm` install normally. For the AppImage, allow
  it to run as a program.

## What it does, and doesn't

- Reads only `LEDForeverSync.lua` and `TradeSkillMaster.lua` from your WoW
  `WTF` folder. It never changes game files.
- Talks only to the display you paired it with, on your home network, over
  the plugin's own port (5771). Nothing goes to the internet.
- Stores its settings (the display's address and the pairing token) in your
  user folder.
- Uninstall it like any other app (Windows: *Settings → Apps*; macOS: drag it
  to the Bin; Linux: your package manager). **Disconnect** in the window first
  if you also want the display to forget this PC. On Linux the start-at-login
  entry stays in `~/.config/autostart` but does nothing once the app is gone;
  turn off **Start at login** first if you'd rather it went too.
- If your router gives the display a new address, the app finds it again on
  its own (by the name it had when you paired).

## Build it yourself

Needs Rust and, on Linux, `webkit2gtk4.1-devel gtk3-devel
libappindicator-gtk3-devel librsvg2-devel openssl-devel` (Fedora names).

```bash
cargo install tauri-cli --version "^2" --locked
cd app/src-tauri
cargo test
cargo tauri build          # installers land in target/release/bundle/
```

Tag `app-vX.Y.Z` to have GitHub Actions build every platform and attach the
installers to a draft release.

License: GPL-3.0.
