# Platter

Every game launcher's games on one platter. Platter finds the launchers on
your PC, files each one's installed games into its own crate, and plays
them like records: flip through the crate, pull one out, drop the needle.

## What it does

- **Launchers first, then games.** Steam (all library folders), Epic Games,
  Xbox / Game Pass (`.GamingRoot` + `MicrosoftGame.config`, DLC stubs
  skipped), EA app, Ubisoft Connect, Battle.net, Riot Client, GOG Galaxy,
  Rockstar, Amazon Games, plus "loose" games found in the uninstall list.
  The first run shows the scan launcher by launcher.
- **Starts each game the launcher's way**: `steam://rungameid/…`, Epic's
  `com.epicgames.launcher://apps/…`, `shell:AppsFolder\<package>!<app>` for
  Xbox, `RiotClientServices.exe --launch-product=…`, `uplay://launch/…`.
- **Shortcuts**: a desktop shortcut per game, or every record in
  Start ▸ Platter.
- **Add what it missed**: drop an `.exe`, `.lnk` or `.url` anywhere on the
  window, browse for one, or file an installed program from the list.
- **Now playing**: a game counts as playing while a process runs from its
  folder; play time, last played and launches are kept per game.
  Utilities that run all day (Wallpaper Engine, Mouse X, Crosshair X) start
  in **B-sides**, and anything can be sent there.
- **Mini player**: a desktop widget (`Mini deck`) that sits under your
  windows: one record at a time from your rotation, spinning while its game
  runs. Closing the main window keeps the widget; "Start with Windows" in
  Settings starts just the widget (`platter.exe --mini`).

## The UI

- **Crate** view: sleeves stand in a 3D crate; scroll, drag or use ← → to
  flip, click to pull one out, click again (or Enter) to play.
- **Wall** view: every sleeve at once; hover slides the record out.
- **Deck**: a turntable with the game's art on the label. Launching swings
  the tonearm on and spins the platter up; while you play, the arm creeps
  across the record over the hour.
- Games without launcher art get a generated sleeve (four designs) coloured
  from their own icon.
- Type anywhere to dig (`cod` finds Call of Duty), Ctrl+D stars a record.

## Build

Needs Rust and Visual Studio 2022's C++ tools.

```
scripts\cargo-msvc.cmd build --release     -> target\release\platter.exe
scripts\cargo-msvc.cmd test --release
```

The `ui\` folder is built into the exe: after UI-only edits, touch
`src\main.rs` before rebuilding.

`platter.exe --dump scan.json` writes what a scan finds without opening a
window. `node tools\preview.mjs scan.json` serves the UI in a browser with a
fake backend over that dump (art from the real files) for UI work.

Data: `%APPDATA%\org.pussinboots.platter\library.json` (play stats,
favourites, hidden, hand-added games, settings). Log:
`%LOCALAPPDATA%\org.pussinboots.platter\platter.log`.

## Limits

- Battle.net, EA, Rockstar and Amazon games start through their own exe
  (their launchers then take over); untested here, as none are installed.
- itch.io, Heroic, Playnite and Minecraft launcher instances aren't read.
- No cover art is fetched from the internet: launchers' local art or a
  generated sleeve.
