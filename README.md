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
- **Downloads and updates**:
  - *Sealed* records are games you own but haven't installed: Steam games
    the signed-in account has played (from its `localconfig.vdf`, names
    from `appcache\appinfo.vdf`) and Riot products the client knows.
    "Unwrap · install" opens Steam's install dialog (`steam://install/<id>`)
    or the Riot Client on that product.
  - Xbox: PC games the account has played and the whole Game Pass for PC
    catalogue (the Xbox app's own cache, `AsyncCache.db`, read-only), one
    per title with Store box art; Game Pass titles get their own shelf. Installing
    one (two clicks: the Store has no dialog of its own) starts the download
    through Windows' Store install API (`AppInstallManager`), with progress;
    if the Store refuses, its Store page opens instead.
  - *New pressings*: Steam games with an update waiting or downloading
    (appmanifest `StateFlags` + byte counts), with live progress; the deck
    cuts the record's grooves as it downloads. "Update in Steam" opens
    Steam's downloads. Xbox games are checked with the Store 30 s after
    start and every 2 hours (never auto-installing); "Update now" starts the
    update from Platter. Epic gets "Check for updates" (its library). Steam
    installs that start show up in the crate by themselves.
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
- Updates can't be forced from outside a launcher: Platter opens the
  launcher's downloads page (Steam's `steam://open/downloads` isn't
  documented anywhere we could check). Only Steam reports pending updates.
- Sealed Steam and Xbox records are games the account has *played* (plus
  Game Pass); bought games it never launched, and Epic/EA/Ubisoft
  libraries, need an online login and aren't listed. The Game Pass list is
  whatever the Xbox app last cached: open the app once if it looks stale.
- The Xbox Store bridge runs PowerShell (the windows crate has no
  `ApplicationModel.Store` bindings); its install mode hasn't been run
  against a real download yet.
- No cover art is fetched from the internet: launchers' local art or a
  generated sleeve.
