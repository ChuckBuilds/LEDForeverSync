# LEDForeverSync app

A small tray app for the gaming PC. It sends what the LEDForeverSync addon
saves to the **WoW: Forever** plugin on your LEDMatrix display, a few seconds
after each logout or `/reload`. There's nothing to configure beyond a
six-digit code.

## Set up

1. Install the **WoW: Forever Characters** plugin on your LEDMatrix display.
   Out of the box it waits for this app and shows a six-digit pairing code.
2. Install the app from the
   [Releases page](https://github.com/ChuckBuilds/LEDForeverSync/releases)
   (Windows `.msi`, macOS `.dmg`, Linux `.deb` / `.rpm` / `.AppImage`).
3. Open it. It finds your WoW: Forever folder and the display by itself.
   Type the code from the panel and click **Connect**. (If the panel has moved
   on, **Show code on the panel** brings the code back for two minutes.)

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

## Privacy and security

For anyone reviewing the app before installing it:

- **Files read:** only `LEDForeverSync.lua` and `TradeSkillMaster.lua` in
  `WTF/Account/*/SavedVariables/` (see `src-tauri/src/wow.rs`). Nothing else
  on the computer is opened, and nothing is ever written to the WoW folder.
- **Network:** only the display you paired with, on your home network, plus
  mDNS to find it (`src-tauri/src/pi.rs`). There's no telemetry, no update
  check and no other server. The window's content security policy only
  allows the app's own files.
- **Pairing:** the six-digit code works only while it's on the panel, and
  wrong guesses lock pairing for longer and longer. The display keeps only a
  hash of the token it hands out; the app keeps the token in its settings
  file, readable only by you.
- **What a paired PC can do:** send character data for the panel to show.
  That's all: it can't run anything on the display or read anything back.
- **Plain HTTP:** the display has no certificate a home network could
  check, so traffic isn't encrypted. Someone who can watch your home
  network's traffic could see your WoW character data and the device token
  (which only lets them send character data to that display). No passwords
  or Battle.net credentials are ever involved.
- **Window permissions:** the window can only call the app's own commands
  (`src-tauri/capabilities/default.json`), and every bit of text from the
  network is inserted as plain text, never as HTML (`ui/app.js`).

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
