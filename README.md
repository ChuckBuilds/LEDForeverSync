# LED Forever Sync

A tiny World of Warcraft: Forever addon that saves each character's progress
for the [LEDMatrix](https://github.com/ChuckBuilds/LEDMatrix) plugin
**WoW: Forever Characters**, so your LED matrix can show level, XP, rested XP,
gold, mail, honor, PvP rank, reputations and more.

It has no UI, never touches the network, and wraps every game API call so a
missing one can't throw errors. Data is written to `WTF/.../SavedVariables/
LEDForeverSync.lua` when you log out or `/reload`, and the **LEDForeverSync
app** (in [`app/`](app/README.md)) sends it to the matrix: install it on the
gaming PC, type the code the panel shows, and it does the rest from the tray.

## Install

- **WowUp**: select your WoW Forever install, *Get Addons → Install from URL*,
  paste `https://github.com/ChuckBuilds/LEDForeverSync`.
- **CurseForge / Wago**: search *LED Forever Sync*.
- **Manual**: download the latest `LEDForeverSync-*-forever.zip` from
  Releases and unzip it into `World of Warcraft/_forever_/Interface/AddOns/`.

## Use

Log in to each character once. `/lfs` prints what was saved. Open your
mailbox now and then so the mail count and expiry stay current (the game
only reveals them at a mailbox; the new-mail flag is tracked everywhere).

## Saved per character

name, surname, faction, race, class, ruleset, level, XP and XP to level,
rested XP and resting state, logout time, gold, guild, zone, honor, PvP rank
and progress, honorable kills, weekly rank points, reputations and the
watched faction, professions, lowest durability and the four most worn items
(slot, name, quality, durability and the game's icon number, which lets the
display show the item's official icon), free bag slots, item level, and mail
(count, unread, soonest expiry).

## Privacy and security

WoW addons can't use the network or touch files, so this addon's only output
is its own SavedVariables file, written by the game. Nothing in it is
secret: it's what the panel shows. It goes no further than your own display,
carried by the app on your home network (see
[the app's notes](app/README.md#privacy-and-security)). Every game call is
wrapped so a missing API can't cause errors. `lua tests/smoke.lua` runs the
addon outside the game against stand-in game functions and checks what it
saves.

## Releasing

Tag `vX.Y.Z` and push the tag: the workflow packages
`LEDForeverSync-X.Y.Z-forever.zip` with BigWigsMods/packager and attaches it
to a GitHub Release. Add `CF_API_KEY` / `WAGO_API_TOKEN` secrets and the
`## X-Curse-Project-ID` / `## X-Wago-ID` toc lines once those projects exist
to publish there as well.

License: GPL-3.0.
