# MotionLaunch

A fast, keyboard-first launcher for Windows 10/11, part of the **Motion** suite
alongside [MotionMusic](https://github.com/MaybeMotion/Motion-Music).

Press **Alt+Space**, type, press **Enter**. Written in Rust.

## What it does

- **Apps**: everything in the Start menu (including Microsoft Store apps and Steam games)
  plus programs in Program Files, with real icons. Fuzzy matching that learns what you use.
- **Files**: searches the folders you choose (Documents, Downloads and Desktop by default),
  kept up to date by a folder watcher. **Ctrl+Enter** shows a file in File Explorer.
- **Calculator**: `15% of 80`, `2^10`, `sqrt(16)`, `200 + 10%`. Enter copies the answer.
- **Web**: "Search the web for …" on every search, plus `g`, `yt`, `b`, `ddg`, `w`, `gh`
  site shortcuts, and typed addresses like `github.com`.
- **System**: lock, sleep, restart, shut down, sign out, empty Recycle Bin and Windows
  Settings pages. Dangerous ones ask first.
- **Snippets and commands**: your own text snippets and hidden PowerShell commands, found
  by keyword, with `{date}`, `{time}` and `{arg}` placeholders.
- **Media**: play/pause, next, previous and now playing (with album art), through
  Windows' media controls; prefers MotionMusic when several apps are playing.

## Look and feel

- 9 built-in themes (Midnight, Daylight, Ember, Ocean, Aurora, Sunset, Forest, Sakura,
  Graphite). Themes are small TOML files shared by all Motion apps: add your own in
  `%APPDATA%\Motion\themes`.
- Frosted-glass background when Windows' Transparency effects are on.
- Opening animations: **Wave**, **Ripple** or **Grow**, from the left, right or centre.
  Results cascade in, and launching something sends out a soft bloom. A reduced-motion
  setting turns it all off.
- Settings window for the shortcut, startup, folders, snippets, themes and motion.
- **One look across the suite**: follows the theme and motion setting shared by the
  Motion apps in `%APPDATA%\Motion\suite.toml` (e.g. set in MotionHub), and shares a
  theme you pick here with them. Settings › Appearance › "Follow the Motion suite theme".

## Speed

Opens in under 10 ms, uses about 1 MB of memory while idle in the tray, and no CPU.

## Building

Requires Rust (MSVC toolchain), the Windows SDK (for the exe icon), and the shared
Motion crates in a folder named `MotionShared` next to this one
([MaybeMotion/Motion-Shared](https://github.com/MaybeMotion/Motion-Shared)):

```powershell
cargo build --release
.\target\release\MotionLaunch.exe
```

Run the tests with `cargo test`. To make a release (exe, zip, notices, checksums in
`dist\`): `.\tools\package.ps1`.

## Changes

- **1.2.0**: follows the Motion suite's shared theme and motion setting (and shares
  yours back); uses the shared MotionShared crates.
- **1.1.0**: Wave/Ripple/Grow opening animations from the left, right or centre;
  results cascade in; launch bloom; six new themes.
- **1.0.0**: apps, files, calculator, web, system commands, snippets, media controls,
  themes, frosted glass and a Settings window.

## Project layout

| Path | What's there |
|---|---|
| `motion-launch/src/providers/` | One file per kind of result (apps, files, calculator, web, system, snippets, media, launcher). Add a new provider by implementing the `Provider` trait. |
| `motion-launch/src/media/` | Media control backends (Windows media controls, media keys; room for a direct MotionMusic backend). |
| `motion-launch/src/ui/` | Styling, widgets, glyph icons and animations. |
| `motion-launch/src/settings.rs` | The Settings window (runs as its own short-lived process). |
| `motion-launch/src/suite_sync.rs` | Following and sharing the suite's look (`suite.toml`). |
| `..\MotionShared\` | Shared crates: `motion-theme` (themes, suite.toml) and `motion-ui` (egui look). |
| `tools/package.ps1` | Builds a release into `dist\`. |

Settings live in `%APPDATA%\MotionLaunch\config.toml`.
